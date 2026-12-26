use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::highlight::layer_highlights_for_line;
use crate::layers::SyntaxLayers;
use hume_core::BufferId;
use hume_editing::edit::TextChange;
use hume_editing::text::BufferText;
use hume_engine::interval_sweep::SpanSweep;
use hume_engine::types::ScopeId;
use hume_rope::column::ByteCol;
use hume_rope::line::ContentLine;
use hume_rope::offset::{ExclusiveRange, InclusiveRange};
use tree_sitter::QueryCursor;

use crate::edits::{ChangeEdits, input_edits_from_changeset, whole_text_edit};
use crate::parse_worker::{ParseDone, ParseOutcome, ParseRequest};
use crate::registry::{GrammarBundle, GrammarSnapshot, LanguageId};

/// The last value stamped on a [`Syntax`]'s committed layers, shared by every
/// attachment so that no two installs, of one buffer or of two, carry the same
/// stamp.
static LAST_COMMITTED_GEN: AtomicU64 = AtomicU64::new(0);

/// What an inline parse resolves injections against, and loads the grammars
/// they name through: a site whose grammar is registered but not loaded gets
/// its layer once `load` loads it.
pub trait InjectionLoader {
    /// The snapshot a parse resolves injections against.
    fn snapshot(&self) -> Arc<GrammarSnapshot>;
    /// Load `ids`, the registered languages a parse found sites for but could
    /// not inject. Whether any of them loaded.
    fn load(&mut self, ids: &[LanguageId]) -> bool;
}

/// A fixed snapshot, which loads nothing.
#[cfg(any(test, feature = "test-util"))]
impl InjectionLoader for &Arc<GrammarSnapshot> {
    fn snapshot(&self) -> Arc<GrammarSnapshot> {
        Arc::clone(self)
    }

    fn load(&mut self, _ids: &[LanguageId]) -> bool {
        false
    }
}

impl<L: InjectionLoader + ?Sized> InjectionLoader for &mut L {
    fn snapshot(&self) -> Arc<GrammarSnapshot> {
        (**self).snapshot()
    }

    fn load(&mut self, ids: &[LanguageId]) -> bool {
        (**self).load(ids)
    }
}

/// Diagnostic info for a broken pending-edit chain: the recorded edits do not
/// lead from the tree's text to the current one, so a text mutation went
/// unrecorded. `recorded` is the first pending edit's starting generation
/// and the last one's ending generation, `None` when no edit was recorded.
/// The editor logs this at `Severity::Trace`; the state machine itself has
/// no message-log access.
#[derive(Debug)]
pub struct ChainBreak {
    pub tree_gen: u64,
    pub generation: u64,
    pub recorded: Option<(u64, u64)>,
}

/// The `InputEdit`s of one text mutation and the two text generations it
/// leads between.
#[derive(Debug)]
pub struct PendingEdit {
    from: u64,
    to: u64,
    edits: ChangeEdits,
}

/// The text generation committed layers describe, and whether they were
/// parsed for it or only edited into its coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LayersAt {
    /// A bake applied the edits leading to this generation; the trees are
    /// not reparsed yet.
    Baked(u64),
    /// A successful parse of this generation.
    Parsed(u64),
}

impl LayersAt {
    fn generation(self) -> u64 {
        match self {
            Self::Baked(generation) | Self::Parsed(generation) => generation,
        }
    }
}

/// Committed parse layers, the generation they describe, and the
/// generation of the grammar snapshot their injections were resolved with.
struct Committed {
    layers: SyntaxLayers,
    at: LayersAt,
    snapshot_generation: u64,
    /// A value from `LAST_COMMITTED_GEN` no other install carries.
    stamp: u64,
}

impl Committed {
    /// Whether these layers were parsed for `generation`, with injections
    /// resolved against a snapshot at least as new as `min_snapshot`.
    fn parsed_for(&self, generation: u64, min_snapshot: u64) -> bool {
        self.at == LayersAt::Parsed(generation) && self.snapshot_generation >= min_snapshot
    }
}

/// Result of one `Syntax::frame_tick` call.
pub struct FrameTickOutcome {
    /// The caller MUST post this request to the parse backend when `Some`.
    pub request: Option<ParseRequest>,
    /// Set when this tick found a broken pending-edit chain.
    pub chain_break: Option<ChainBreak>,
}

/// All per-buffer tree-sitter state: the attached grammar, committed parse
/// layers, generation bookkeeping, pending `InputEdit`s awaiting a bake, and
/// the in-flight request generation.
///
/// One type for the attachment, generations, trees, and in-flight tracking:
/// desync is unrepresentable because there is only one place to look.
pub struct Syntax {
    /// The attached root grammar bundle. Immutable for this attachment's
    /// lifetime: a grammar swap replaces the whole `Syntax` via a fresh
    /// `attach` call, it never mutates this field in place.
    bundle: Arc<GrammarBundle>,
    /// Committed parse layers. `None` until the first successful parse
    /// installs. Bakes and successful installs move their generation;
    /// a failed parse leaves it.
    committed: Option<Committed>,
    /// `generation` of the most recently installed parse result, successful
    /// or failed: the last generation a parse was attempted for, which
    /// `frame_tick` does not post again. `None` until `install` has run at
    /// least once or `attach` finds empty text, which keeps the first parse
    /// of a text at generation 0 from reading as already attempted, and
    /// again after [`Self::reresolve_injections`]. Whether
    /// the layers are up to date is [`Self::is_current`]'s question, not
    /// this one's.
    parsed_gen: Option<u64>,
    /// Mutations recorded since the last bake or install, in order. A chain
    /// that starts at the committed layers' generation, ends at the current
    /// `generation`, and has each mutation start where the previous one
    /// ended enables in-place baking; a broken link forces a full reparse.
    /// Generations identify texts rather than count edits, so a link may
    /// skip numbers.
    pending_edits: Vec<PendingEdit>,
    /// `generation` of the posted-but-unanswered parse request, if any. No
    /// `config_gen` slot is needed: `bundle` never changes within one
    /// attachment, so the posted config is always `bundle.config_gen`.
    in_flight: Option<u64>,
    /// The oldest grammar snapshot whose injection resolution is current:
    /// layers resolved with an older one may lack a layer for a grammar
    /// loaded since. Raised by [`Self::reresolve_injections`].
    min_snapshot_generation: u64,
    /// Scratch for the overlap flattener, reused across `spans_in`
    /// calls. Lives here (not per-frame in the engine) because it survives
    /// `install`: `SyntaxLayers` is rebuilt wholesale on every install,
    /// `Syntax` is not.
    span_sweep: Mutex<SpanSweep<u8>>,
    /// The query cursor `header_lines` and `fold_starts` run every layer's
    /// queries on, reused across calls. Lives on `Syntax` because it
    /// survives `install`, which rebuilds `SyntaxLayers`.
    line_cursor: Mutex<QueryCursor>,
}

impl Syntax {
    /// A fresh, unparsed attachment: no committed layers, no in-flight
    /// request, no parse attempted.
    fn detached(bundle: Arc<GrammarBundle>) -> Self {
        Self {
            bundle,
            committed: None,
            parsed_gen: None,
            pending_edits: Vec::new(),
            in_flight: None,
            min_snapshot_generation: 0,
            span_sweep: Mutex::new(SpanSweep::default()),
            line_cursor: Mutex::new(QueryCursor::new()),
        }
    }

    /// Create a fresh attachment for `text`. Empty text short-circuits:
    /// `parsed_gen` is set to its generation immediately, no request is
    /// built, `in_flight` stays `None`. Otherwise returns the initial
    /// full-parse request; the caller MUST post it to the parse backend.
    pub fn attach(
        bundle: Arc<GrammarBundle>,
        bid: BufferId,
        text: &BufferText,
        langs: &Arc<GrammarSnapshot>,
    ) -> (Self, Option<ParseRequest>) {
        let generation = text.generation();
        let mut syn = Self::detached(Arc::clone(&bundle));

        if text.len_bytes() == 0 {
            syn.parsed_gen = Some(generation);
            return (syn, None);
        }

        let req = ParseRequest {
            bid,
            generation,
            bundle,
            text: text.clone(),
            prior: None,
            langs: Arc::clone(langs),
        };
        syn.in_flight = Some(generation);
        (syn, Some(req))
    }

    /// Parse `text` once, synchronously, into a ready-to-query attachment,
    /// with no async worker round-trip, no `frame_tick`/`install` dance. For
    /// small, static, one-shot content that isn't a real editor buffer (a
    /// hover popup's markdown): the content never changes after this call,
    /// so there is nothing to incrementally reparse, and the popup already
    /// persists across frames, so a one-frame async delay would buy nothing.
    ///
    /// `loader` resolves any fenced-code injections the content contains.
    pub fn attach_sync(
        bundle: Arc<GrammarBundle>,
        text: &BufferText,
        loader: impl InjectionLoader,
    ) -> Self {
        let mut syn = Self::detached(Arc::clone(&bundle));

        if text.len_bytes() == 0 {
            return syn;
        }

        syn.ensure_current(text, loader);
        syn
    }

    /// Record the `InputEdit`s of `change`, translated against its old text.
    /// Must be recorded after every text mutation.
    pub fn record_edit(&mut self, change: &TextChange<'_>) {
        self.pending_edits.push(PendingEdit {
            from: change.before().generation(),
            to: change.after().generation(),
            edits: input_edits_from_changeset(change.changes(), change.before().rope()),
        });
    }

    /// Record that `after` replaced `before` wholesale, as one edit over the
    /// whole text, so a tree baked through it names no line `after` lacks.
    pub fn record_replace(&mut self, before: &BufferText, after: &BufferText) {
        self.pending_edits.push(PendingEdit {
            from: before.generation(),
            to: after.generation(),
            edits: whole_text_edit(before.rope(), after.rope()),
        });
    }

    /// Per-frame driver. In order: gen-gate (a parse of this generation was
    /// already attempted → no request), bake pending edits into the
    /// committed layers, in-flight dedup (a request for this exact
    /// `generation` is already posted → no request), then build the next
    /// incremental request and record it as in-flight. The caller MUST post
    /// a returned request.
    pub fn frame_tick(
        &mut self,
        bid: BufferId,
        text: &BufferText,
        langs: &Arc<GrammarSnapshot>,
    ) -> FrameTickOutcome {
        let generation = text.generation();
        if self.parsed_gen == Some(generation) {
            return FrameTickOutcome {
                request: None,
                chain_break: None,
            };
        }

        let chain_break = self.bake(generation);

        if self.in_flight == Some(generation) {
            return FrameTickOutcome {
                request: None,
                chain_break,
            };
        }

        let req = self.build_request(bid, generation, text, langs);
        self.in_flight = Some(generation);
        FrameTickOutcome {
            request: Some(req),
            chain_break,
        }
    }

    /// Build the next incremental (or, absent committed layers at
    /// `generation`, full) parse request: the shared tail of `frame_tick` and
    /// `ensure_current`, which differ only in how the result reaches
    /// `install` (posted to the async worker vs. run inline).
    fn build_request(
        &self,
        bid: BufferId,
        generation: u64,
        text: &BufferText,
        langs: &Arc<GrammarSnapshot>,
    ) -> ParseRequest {
        let prior = self
            .committed
            .as_ref()
            .filter(|committed| committed.at.generation() == generation)
            .map(|committed| committed.layers.prior());

        ParseRequest {
            bid,
            generation,
            bundle: Arc::clone(&self.bundle),
            text: text.clone(),
            prior,
            langs: Arc::clone(langs),
        }
    }

    /// Bring the committed tree up to date with `generation` *synchronously*,
    /// bypassing the async worker entirely. A structural command (text
    /// object, navigation) reads the tree after `frame_tick` has already run
    /// for the frame, but `frame_tick` only *posts* a reparse request. The
    /// worker may still be parsing it on another thread when the query runs,
    /// most reliably during macro replay, which settles between keys but
    /// dispatches the next one faster than tree-sitter finishes. Either way
    /// the committed tree can be a generation behind by the time a query
    /// needs it, which would return wrong spans (or panic on a byte offset
    /// past the pre-edit tree's end). This closes that window at the query
    /// site instead of relying on the next frame's `frame_tick`.
    ///
    /// Bakes pending edits first, same as `frame_tick`; when the chain is
    /// intact the *root* tree's reparse is incremental and sub-frame. A full
    /// parse only happens before the worker has delivered the buffer's first
    /// tree, or after a broken edit chain, both already bounded by
    /// `syntax-highlight-max-bytes` refusing to attach syntax at all above
    /// that size. Inside a macro or dot-repeat batch, every step after the
    /// first sees an intact chain and reparses the root incrementally. An
    /// *injected* layer (a fenced code block, `markdown.inline`) whose
    /// committed layer of the same grammar and depth covers the same ranges
    /// is kept as it is when no edit touched those ranges, and reparsed
    /// incrementally otherwise; any other layer parses in full. A layer's
    /// injections query runs again only over the bytes where its matches
    /// can have changed.
    ///
    /// An injection site whose grammar `loader` loads gets its layer before
    /// this returns.
    ///
    /// Leaves `in_flight` untouched: an asynchronous request
    /// already posted for an earlier generation is left to arrive and be
    /// discarded by `install`'s own generation guard, rather than cancelled
    /// or raced here.
    pub fn ensure_current(
        &mut self,
        text: &BufferText,
        loader: impl InjectionLoader,
    ) -> Option<ChainBreak> {
        let generation = text.generation();
        // See `is_current` for why `parsed_gen` alone is the wrong gate here.
        if self.is_current(generation) {
            return None;
        }

        let chain_break = self.bake(generation);
        self.parse_now(text, loader);
        chain_break
    }

    /// Parse `text` on the calling thread against the committed layers and
    /// install the result, parsing again while the install loads a grammar
    /// the parse could not inject. Each round turns a registered grammar
    /// loaded or failed, so the loop ends.
    fn parse_now(&mut self, text: &BufferText, mut loader: impl InjectionLoader) {
        let generation = text.generation();
        let mut parser = tree_sitter::Parser::new();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        loop {
            // The result is installed here, so the request's `bid` is never read.
            let req = self.build_request(BufferId::default(), generation, text, &loader.snapshot());
            let done = crate::parse_worker::do_parse(&mut parser, req, &cancel);
            if !self.install(done, generation, &mut loader) {
                break;
            }
        }
    }

    /// Have the next parse resolve injections again with `langs`, a
    /// snapshot in which a grammar has loaded since the committed layers
    /// were resolved. The committed layers stay: the renderer keeps drawing
    /// them, and the next parse reuses every layer of theirs that is still
    /// valid, parsing only the layers the newly loaded grammars inject.
    pub fn reresolve_injections(&mut self, langs: &GrammarSnapshot) {
        self.min_snapshot_generation = self.min_snapshot_generation.max(langs.generation());
        self.parsed_gen = None;
    }

    /// Bake `pending_edits` into the committed `layers`. No-op (and no
    /// `ChainBreak`) when there is no committed tree yet or nothing pending,
    /// checked *before* the chain-contiguity test so edits recorded before
    /// the first parse lands never trace-log or clear pending here.
    ///
    /// On a complete chain (from the committed layers' generation to
    /// `generation`, every mutation starting where the previous one ended):
    /// applies every recorded `InputEdit` to the committed layers
    /// (`SyntaxLayers::apply_edits`), marks them baked at `generation`,
    /// clears `pending_edits`.
    ///
    /// On a broken chain: clears `pending_edits` (so the caller's request
    /// carries no prior layers and parses in full) and leaves the layers
    /// untouched, returning the break info for the caller to log.
    fn bake(&mut self, generation: u64) -> Option<ChainBreak> {
        let committed = self.committed.as_mut()?;
        let tree_gen = committed.at.generation();
        let recorded = self
            .pending_edits
            .first()
            .zip(self.pending_edits.last())
            .map(|(first, last)| (first.from, last.to));
        if recorded.is_none() && tree_gen == generation {
            return None;
        }

        let chain_ok = recorded == Some((tree_gen, generation))
            && self.pending_edits.windows(2).all(|w| w[1].from == w[0].to);
        if chain_ok {
            committed
                .layers
                .apply_edits(self.pending_edits.iter().map(|e| &e.edits));
            committed.at = LayersAt::Baked(generation);
            self.pending_edits.clear();
            None
        } else {
            // The tree's positions name a text no recorded edit leads from,
            // so no reader may see it until the full reparse lands.
            self.committed = None;
            self.pending_edits.clear();
            Some(ChainBreak {
                tree_gen,
                generation,
                recorded,
            })
        }
    }

    /// Install a `ParseDone` result.
    ///
    /// Clears `in_flight` when `done` matches the posted request (`generation`
    /// equal, and `config_gen` equal; a done from a *previous* attachment
    /// fails the config match and must not clear a newer attachment's
    /// in-flight record). Discards the parse outcome itself (without
    /// touching `parsed_gen`) on a config-gen mismatch (grammar swapped
    /// in flight), a stale `generation` (text moved on since submission), or a
    /// `generation` whose layers are already installed (a synchronous
    /// `ensure_current` beat an asynchronous request to the same generation:
    /// the late arrival is redundant or resolved fewer injections, so it must
    /// not replace them). The already-installed check runs after the
    /// `in_flight` clear above: an async result superseded this way still
    /// answered its own posted request and must still clear it, or a later
    /// `frame_tick` would dedup against a request that will never resolve.
    ///
    /// "Already installed" means the committed layers were parsed for
    /// `generation` with a snapshot at least as new as `done`'s, current or
    /// not. Layers only baked to it are replaced, whether a frame posted the
    /// request for them or an earlier parse of that generation failed.
    ///
    /// A failed parse leaves the committed layers as they were and only
    /// marks the generation attempted (`parsed_gen`).
    ///
    /// A result resolved with a snapshot older than
    /// [`Self::reresolve_injections`] asked for still installs, as layers that
    /// are not current, but leaves the generation unattempted, so the next
    /// `frame_tick` posts a request that resolves injections again.
    ///
    /// When the installed parse found sites whose grammars are registered but
    /// not loaded, `loader` loads them, and if any loads, injections resolve
    /// again as [`Self::reresolve_injections`] does. Returns whether they do.
    pub fn install(
        &mut self,
        done: ParseDone,
        current_generation: u64,
        mut loader: impl InjectionLoader,
    ) -> bool {
        let ParseDone {
            generation,
            bundle,
            snapshot_generation,
            outcome,
            ..
        } = done;

        if bundle.config_gen != self.bundle.config_gen {
            return false; // superseded attachment: must not clear the new one's in_flight
        }
        if self.in_flight == Some(generation) {
            self.in_flight = None;
        }
        if generation != current_generation {
            return false;
        }
        if self
            .committed
            .as_ref()
            .is_some_and(|committed| committed.parsed_for(generation, snapshot_generation))
        {
            return false;
        }

        let unloaded = match outcome {
            ParseOutcome::Ok(parsed) => {
                let mut layers = Vec::with_capacity(1 + parsed.injected.len());
                layers.push(parsed.root);
                layers.extend(parsed.injected);
                self.committed = Some(Committed {
                    layers: SyntaxLayers::new(layers),
                    at: LayersAt::Parsed(generation),
                    snapshot_generation,
                    stamp: LAST_COMMITTED_GEN.fetch_add(1, Ordering::Relaxed) + 1,
                });
                // Every recorded edit ends at or before the current
                // generation, which this result is for.
                self.pending_edits.clear();
                parsed.unloaded
            }
            ParseOutcome::ParseFailed => Vec::new(),
        };

        if snapshot_generation >= self.min_snapshot_generation {
            self.parsed_gen = Some(generation);
        }
        let reresolve = !unloaded.is_empty() && loader.load(&unloaded);
        if reresolve {
            self.reresolve_injections(&loader.snapshot());
        }
        reresolve
    }

    /// Committed layers for the renderer, current or not. `None` until the
    /// first successful install.
    pub fn layers(&self) -> Option<&SyntaxLayers> {
        self.committed.as_ref().map(|committed| &committed.layers)
    }

    /// The attached root grammar bundle, read by `sweep_buffers_for_grammars`
    /// to check whether it has an injections query.
    pub fn bundle(&self) -> &Arc<GrammarBundle> {
        &self.bundle
    }

    /// Whether the buffer has foldable regions to name: its root grammar
    /// does, or a layer injected into the committed tree does. The root
    /// answers before the first parse lands.
    pub fn can_fold(&self) -> bool {
        self.bundle.folds.is_some() || self.layers().is_some_and(SyntaxLayers::can_fold)
    }

    /// Names the committed layers, `None` while there are none: it differs
    /// after every install that replaces them, so a reader can tell when the
    /// scopes it settled a view against have changed.
    /// [`Self::reresolve_injections`] does not reset it, as it does
    /// `parsed_gen`.
    pub fn committed_gen(&self) -> Option<u64> {
        self.committed.as_ref().map(|committed| committed.stamp)
    }

    /// Whether a request posted for `generation` has not been answered yet.
    pub fn is_in_flight_at(&self, generation: u64) -> bool {
        self.in_flight == Some(generation)
    }

    pub fn parsed_gen(&self) -> Option<u64> {
        self.parsed_gen
    }

    /// Whether the committed layers were parsed for `generation`, with
    /// injections resolved since the last [`Self::reresolve_injections`]:
    /// the freshness question every reader means, and the gate
    /// [`Self::ensure_current`] skips its reparse on.
    ///
    /// `parsed_gen` is the tempting wrong answer: a failed parse advances it
    /// over layers that predate the edit, or were only baked to it, and a
    /// structural query reading them hands `byte_to_char` an offset past the
    /// buffer's end or spans of the pre-edit structure.
    pub fn is_current(&self, generation: u64) -> bool {
        self.committed
            .as_ref()
            .is_some_and(|committed| committed.parsed_for(generation, self.min_snapshot_generation))
    }

    /// Whether the committed layers resolved their injections with a
    /// snapshot older than [`Self::reresolve_injections`] asked for, so a
    /// parse can add a layer they lack.
    pub fn reresolve_pending(&self) -> bool {
        self.committed
            .as_ref()
            .is_some_and(|committed| committed.snapshot_generation < self.min_snapshot_generation)
    }

    /// The committed layers when they describe `generation` (see
    /// [`Self::is_current`]), for a reader that must not see an older text's.
    pub fn current_layers(&self, generation: u64) -> Option<&SyntaxLayers> {
        self.layers().filter(|_| self.is_current(generation))
    }

    /// The shapes of the injected layers a fresh resolution gives over the
    /// installed root tree, in installed order. Panics unless the
    /// installed layers describe `text`.
    #[cfg(any(test, feature = "test-util"))]
    pub fn injected_shapes_resolved_afresh(
        &self,
        text: &BufferText,
        langs: &GrammarSnapshot,
    ) -> Vec<crate::layers::LayerShape> {
        let layers = self
            .current_layers(text.generation())
            .expect("the installed layers describe the text");
        let (_, shapes) = layers.layers[0].injections_resolved_afresh(text.rope(), langs);
        shapes
    }

    /// The generation the committed layers describe, parsed or baked.
    #[cfg(any(test, feature = "test-util"))]
    pub fn tree_gen(&self) -> Option<u64> {
        self.committed
            .as_ref()
            .map(|committed| committed.at.generation())
    }

    #[cfg(any(test, feature = "test-util"))]
    pub fn pending_edits(&self) -> &[PendingEdit] {
        &self.pending_edits
    }

    #[cfg(any(test, feature = "test-util"))]
    pub fn is_in_flight(&self) -> bool {
        self.in_flight.is_some()
    }
}

impl hume_engine::providers::SyntaxSource for Syntax {
    fn spans_in(
        &self,
        line_idx: hume_rope::line::ContentLine,
        bytes: ExclusiveRange<ByteCol>,
        rope: &ropey::Rope,
        out: &mut Vec<(ExclusiveRange<ByteCol>, ScopeId)>,
    ) {
        let Some(layers) = self.layers() else {
            return;
        };
        let mut sweep = self.span_sweep.lock().expect("span sweep lock poisoned");
        layer_highlights_for_line(layers, line_idx, bytes, rope, &mut sweep, out);
    }

    /// Every layer covering `line` answers through its `context.scm`, or,
    /// without one, through its `textobjects.scm` function and class
    /// objects. Sorting merges the layers outer to inner: an injected
    /// layer's scopes lie inside its host's, so their headers come later.
    fn header_lines(&self, line: ContentLine, rope: &ropey::Rope, out: &mut Vec<ContentLine>) {
        out.clear();
        let Some(layers) = self.layers() else {
            return;
        };
        let (bytes, covering) = layers.covering_line(rope, line);
        // A scope containing `line` below its header holds the line's first
        // byte, so the query reads that byte alone and visits none of the
        // scopes that open and close inside the line.
        let first_byte = bytes.start..bytes.start + 1;
        let mut cursor = self.line_cursor.lock().expect("line cursor lock poisoned");
        for layer in covering {
            if let Some(query) = &layer.bundle.context {
                query.header_lines(
                    &mut cursor,
                    &layer.tree,
                    rope,
                    first_byte.clone(),
                    line,
                    out,
                );
            }
        }
        out.sort_unstable();
        out.dedup();
    }

    fn fold_starts(
        &self,
        lines: InclusiveRange<ContentLine>,
        rope: &ropey::Rope,
        out: &mut Vec<ContentLine>,
    ) {
        let Some(layers) = self.layers() else {
            return;
        };
        let mut cursor = self.line_cursor.lock().expect("line cursor lock poisoned");
        layers.fold_starts(&mut cursor, rope, lines, out);
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod injection_reuse_tests;

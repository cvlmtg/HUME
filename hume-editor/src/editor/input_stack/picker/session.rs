//! Fuzzy-picker data store. Sibling of `CompletionSession`
//! (`editor/completion/session.rs`), not a generalization of it: item shape,
//! query origin, accept semantics, lifetime, scale, and scroll model all
//! differ between the two, so a shared abstract core would be parameterized
//! over six axes for two call sites, not worth it unless the bodies
//! converge later. Mirrors completion's `rank_scratch` reuse and
//! reset-on-rerank patterns.

use std::cmp::Reverse;
use std::sync::Arc;

use hume_core::{HostToken, TruncateEnd};
use hume_platform::process::line_source::SpawnedLineSource;
use hume_rope::width::CursorWindow;
use hume_scripting::host::{
    LivePickerOpts, PickerBinding, PickerCommonOpts, PickerOpts, PickerProc, display_item,
};
use hume_scripting::{Callback, Rooted, ScriptValue};
use hume_ui::list_row::ListRow;

use super::super::super::fuzzy::{FuzzyMatcher, FuzzyProfile};
use super::super::super::line_input::{LineEdit, LineInput};
use super::super::super::replay::{Choice, Picked};
use super::super::list_row::{RenderCall, RenderedRows};
use hume_scripting::CanonicalKey;

/// One row in a picker: a display string matched against the query and an
/// opaque payload handed to a keymap binding verbatim: a script's own
/// value, or the line a picker source read. Rust never interprets the
/// payload. The panel shows the display, or with `#:render` the row it
/// made, which may differ from it.
pub(in crate::editor) struct PickerItem(Item);

enum Item {
    /// A `(display . payload)` pair a script fed.
    Script { display: String, payload: Rooted },
    /// A line a picker source read, its own payload. `shown` is the line
    /// with each NUL as `:`, kept only when the line has a NUL, so a
    /// source's thousands of lines are each stored once.
    Line {
        line: String,
        shown: Option<Box<str>>,
    },
}

impl PickerItem {
    /// The item for a line a picker source read. A source without `--nul`
    /// (`rg --vimgrep --null`) puts a NUL inside a line as a field
    /// separator, which would paint as a `<0>` placeholder; `:` is what the
    /// tool prints there without that flag, so the item shows and matches
    /// that. The payload keeps the raw byte so a plugin can split a path
    /// that contains a colon.
    pub(in crate::editor) fn line(line: String) -> Self {
        let shown = line
            .contains('\0')
            .then(|| line.replace('\0', ":").into_boxed_str());
        Self(Item::Line { line, shown })
    }

    /// The text the query matches and the panel shows without `#:render`.
    pub(in crate::editor) fn display(&self) -> &str {
        match &self.0 {
            Item::Script { display, .. } => display,
            Item::Line { line, shown } => shown.as_deref().unwrap_or(line),
        }
    }

    /// The value a keymap binding receives for this item.
    pub(in crate::editor) fn payload(&self) -> ScriptValue {
        match &self.0 {
            Item::Script { payload, .. } => ScriptValue::Held(payload.clone()),
            Item::Line { line, .. } => ScriptValue::String(line.clone()),
        }
    }
}

/// `UiHost`'s wire shape for a batch of items, converted. `open_picker` and
/// `picker_feed` in `EditorHostImpl` each need this same conversion before
/// handing a batch to the store; kept here rather than duplicated at each
/// call site because `hume-scripting`'s `UiHost` trait cannot name
/// `PickerItem`, an `hume-editor`-private type.
pub(in crate::editor) fn picker_items(items: Vec<(String, Rooted)>) -> Vec<PickerItem> {
    items
        .into_iter()
        .map(|(display, payload)| PickerItem(Item::Script { display, payload }))
        .collect()
}

/// A streaming source bundled with the exit-code allowlist it was attached
/// with. One field instead of two on `PickerSession` so a respawn (a second
/// `attach_source` replacing this field) can never separate a source from
/// the codes that decide whether its own exit is a failure.
struct AttachedSource {
    source: SpawnedLineSource,
    ok_exit_codes: Vec<i32>,
    /// Set at attach time for a live requery's source: its first batch
    /// replaces `items` wholesale instead of appending, so the previous
    /// pattern's rows stay on screen until this source actually has
    /// something to show. Scoped to the source, not the session, so a
    /// batch still queued from the *outgoing* source (killed by a
    /// respawn but not yet drained) can never carry this flag; only the
    /// source actually attached when a batch arrives can.
    supersedes_rows: bool,
    /// The feed token current when it was attached, the one its rows
    /// arrive under.
    feed: HostToken,
    /// The query current when it was attached, the one its rows answer.
    query: String,
}

/// Whether the query drives the local fuzzy filter (`picker-show!`) or an
/// external source (`picker-show-live!`). Its `Live`-ness is read directly
/// wherever "is this session live" matters: no separate bool duplicating
/// it, and no `Option` whose `None` arm stands for a mode without naming it.
enum PickerMode {
    Filter,
    /// Every query mutator fires `on_query_change` with the new query
    /// instead of the query driving the local fuzzy filter; see
    /// `rebuild_filtered`'s doc for why a live session's ranking is always
    /// the identity permutation over `items`.
    Live {
        on_query_change: Callback,
        /// The query the rows in `items` answer: the one current when the
        /// feed or source that last changed them was made. Lags `query` from
        /// a keystroke until a feed or source made for the new query
        /// delivers.
        rows_query: String,
    },
}

impl PickerMode {
    fn is_live(&self) -> bool {
        matches!(self, PickerMode::Live { .. })
    }
}

/// The one "are results still arriving" state for a session: a single
/// signal, so `#:pending` and "is a source attached" can never disagree the
/// way two independently-tracked fields could.
enum Population {
    /// Everything the session will ever get is already in `items`.
    Complete,
    /// `#:pending`: results arrive out-of-band (`spawn-async!` +
    /// `picker-push!`), so there is no source here to ask. Cleared by the
    /// first applied `push`/`replace`, even an empty batch. A clean
    /// `git status`, say, still means the job is done.
    Awaiting,
    /// A streaming `picker-source-spawn!` source is attached; cleared on
    /// disconnect (`take_source`), explicit stop, or respawn.
    Streaming(AttachedSource),
}

/// Rust-side store for one open picker: items, query, ranked indices,
/// selection, scroll, keymap, and a stale-push-or-replace guard token. Scheme
/// drives it through `picker-show!`/`picker-show-live!`/`picker-push!`/
/// `picker-replace!`/`picker-move!`/`picker-close!`;
/// this module has no script-facing surface of its own.
pub(in crate::editor) struct PickerSession {
    /// Append-only via `append`, the common case, and what lets it preserve
    /// a selection by index (see `rerank_keeping_selection`).
    /// `replace_items` is the one mutator that breaks this: it clears the
    /// vec wholesale before re-extending it, for a live requery that must
    /// drop the previous pattern's rows. `append` itself can also take this
    /// path; see its `take_supersede` exception, doc'd there rather than
    /// here.
    items: Vec<PickerItem>,
    query: LineInput,
    /// Ranked indices into `items`, rebuilt on every rerank.
    filtered: Vec<u32>,
    /// Reused scoring buffer (`(score, item index)`), cleared, never
    /// reallocated, across reranks.
    rank_scratch: Vec<(u32, u32)>,
    /// One instance per session; owns nucleo's reusable scoring buffers.
    matcher: FuzzyMatcher,
    /// Index into `filtered`. `0` whenever `filtered` is empty.
    selected: usize,
    /// First visible row index into `filtered`.
    scroll: usize,
    /// `#:on-close`, fired once when the picker closes.
    on_close: Option<Callback>,
    /// Label painted before the query in the input line, e.g. `"files: "`.
    /// Empty by default: an empty prompt renders identically to no prompt
    /// at all.
    prompt: String,
    /// Which end of an over-long row is cut (`#:truncate`); see
    /// [`TruncateEnd`].
    truncate: TruncateEnd,
    /// `#:render`, how a row is shown (see `UiHost::open_picker`'s doc),
    /// and the rows it made for the current [`Self::render_query`], by their
    /// index in `items`.
    rendered: Option<RenderedRows>,
    /// Identifies this session to Scheme. [`super::session_for_token`] and
    /// [`super::session_for_feed`] are the guards every token-scoped picker
    /// mutation checks before reaching a `&mut PickerSession` at all.
    token: HostToken,
    /// The token feeds must carry. Equal to `token` until a live session's
    /// query changes; each change mints a new one, so a source still
    /// answering an earlier query is refused like any stale token.
    feed_token: HostToken,
    /// Whether results are still arriving, and how; see [`Population`].
    /// Owning a `Streaming` source here, rather than in some separate
    /// registry, is what makes kill-on-close/replace automatic:
    /// `SpawnedLineSource`'s `Drop` kills the child, and this field is
    /// dropped whenever the session itself is (`close_picker`'s `take()`,
    /// `open_picker`'s replace).
    population: Population,
    /// Whether the query drives the local fuzzy filter or an external
    /// source; see [`PickerMode`].
    mode: PickerMode,
    /// The feed token the rows in `items` arrived under. A live session's
    /// lags `feed_token` from a keystroke until a feed or source made for
    /// the new query delivers; see [`Self::requery_out`].
    rows_feed: HostToken,
    /// Every key the picker answers besides typing, no key twice. A linear
    /// scan, not a map: a keymap holds a dozen entries or so, where scanning
    /// a `Vec` beats hashing into a map.
    keymap: Vec<(CanonicalKey, PickerProc)>,
    /// The key pressed while the rows were due ([`Self::rows_due`]), with
    /// the item binding it runs once they are in. The editor takes no other
    /// input while it is set, so it holds one key at most, and it goes with
    /// the session when the picker closes.
    waiting: Option<(CanonicalKey, Callback)>,
    /// Whether every item came from the list `picker-show!` opened with: no
    /// `#:pending`, no `picker-show-live!`, and nothing fed since (`push`,
    /// `replace`, an attached source). Only then does a re-run `picker-show!`
    /// rebuild the same items as it opens, so `.` can replay a pick by its
    /// text; see [`Self::picked`].
    items_from_opener: bool,
}

impl PickerSession {
    /// `picker-show!`: opens with `items`, the list it was given. An empty list
    /// is not a batch arrival: nothing has come back yet, so `#:pending`
    /// survives it; a non-empty one goes through `append`, which clears
    /// `pending` because a populated list needs no "still arriving" marker.
    /// Every later feed clears `items_from_opener`. `Err` when two of
    /// `keymap`'s specs name the same key.
    pub(in crate::editor) fn new(
        keymap: Vec<PickerBinding>,
        opts: PickerOpts,
        items: Vec<PickerItem>,
    ) -> Result<Self, String> {
        let population = if opts.pending {
            Population::Awaiting
        } else {
            Population::Complete
        };
        let mut session = Self::build(keymap, opts.common, population, PickerMode::Filter)?;
        if !items.is_empty() {
            session.append(items);
        }
        Ok(session)
    }

    /// `picker-show-live!`: always live from construction, and always opens
    /// empty: unlike `picker-show!`, there is no `items`/`#:pending` here for the
    /// caller to seed with, since a live session is populated entirely
    /// through its own `on_query_change` (which itself drives
    /// `picker-push!`/`picker-replace!`/`picker-source-spawn!`):
    /// `population` starts `Complete` and only changes once a source
    /// actually attaches. `Err` as for [`Self::new`].
    pub(in crate::editor) fn new_live(
        keymap: Vec<PickerBinding>,
        opts: LivePickerOpts,
    ) -> Result<Self, String> {
        let mode = PickerMode::Live {
            on_query_change: opts.on_query_change,
            rows_query: opts.common.query.clone(),
        };
        Self::build(keymap, opts.common, Population::Complete, mode)
    }

    fn build(
        keymap: Vec<PickerBinding>,
        common: PickerCommonOpts,
        population: Population,
        mode: PickerMode,
    ) -> Result<Self, String> {
        let keys: Vec<CanonicalKey> = keymap.iter().map(|entry| entry.key).collect();
        for (i, key) in keys.iter().enumerate() {
            if let Some(first) = keys[..i].iter().position(|seen| seen == key) {
                return Err(format!(
                    "keymap: \"{}\" and \"{}\" name the same key",
                    keymap[first].spec, keymap[i].spec
                ));
            }
        }
        let keymap = keys
            .into_iter()
            .zip(keymap)
            .map(|(key, entry)| (key, entry.binding))
            .collect();
        let PickerCommonOpts {
            prompt,
            query,
            truncate,
            render,
            on_close,
        } = common;
        let token = HostToken::mint();
        Ok(Self {
            items: Vec::new(),
            query: LineInput::new(query),
            filtered: Vec::new(),
            rank_scratch: Vec::new(),
            matcher: FuzzyMatcher::new(FuzzyProfile::Picker),
            selected: 0,
            scroll: 0,
            on_close,
            prompt,
            truncate,
            rendered: render.map(|render| RenderedRows::new(render, 0)),
            token,
            feed_token: token,
            items_from_opener: !mode.is_live() && matches!(population, Population::Complete),
            population,
            mode,
            rows_feed: token,
            keymap,
            waiting: None,
        })
    }

    pub(in crate::editor) fn token(&self) -> HostToken {
        self.token
    }

    /// The token a feed must carry to add rows (`picker-push!`,
    /// `picker-replace!`, `picker-source-spawn!`).
    pub(in crate::editor) fn feed_token(&self) -> HostToken {
        self.feed_token
    }

    /// Whether `token` may act on the session itself (`picker-close!`,
    /// `picker-source-stop!`): the session token, or the current feed token.
    pub(in crate::editor) fn accepts(&self, token: HostToken) -> bool {
        token == self.token || token == self.feed_token()
    }

    pub(in crate::editor) fn truncate(&self) -> TruncateEnd {
        self.truncate
    }

    pub(in crate::editor) fn prompt(&self) -> &str {
        &self.prompt
    }

    /// Whether results are still arriving: `population` is anything but
    /// `Complete`, or a live requery is out.
    pub(in crate::editor) fn is_pending(&self) -> bool {
        self.requery_out() || !matches!(self.population, Population::Complete)
    }

    /// Whether a live session's query changed and its requery (stop old
    /// source, debounce, spawn new one) has delivered nothing: the rows
    /// arrived under an earlier feed token. `population` cannot say so:
    /// `picker-source-stop!` takes the source and resets it to `Complete`
    /// well before the respawn's first batch lands. A batch still in flight
    /// from the outgoing source arrives under that source's token, so it
    /// does not end the wait.
    fn requery_out(&self) -> bool {
        self.rows_feed != self.feed_token
    }

    /// Whether an item binding called now would get a row of another query,
    /// or none while one may still arrive: a live requery has not delivered,
    /// or nothing matches and results are still arriving. A picker that
    /// shows a match for its query has its rows in, whatever arrives after.
    pub(in crate::editor) fn rows_due(&self) -> bool {
        self.requery_out()
            || (self.filtered.is_empty() && !matches!(self.population, Population::Complete))
    }

    /// Holds `key` until the rows are in, when `binding`, its item binding,
    /// runs.
    pub(in crate::editor) fn wait(&mut self, key: CanonicalKey, binding: Callback) {
        self.waiting = Some((key, binding));
    }

    /// Whether a key waits for the rows.
    pub(in crate::editor) fn key_waits(&self) -> bool {
        self.waiting.is_some()
    }

    /// Drops the waiting key, if there is one, unrun.
    pub(in crate::editor) fn cancel_wait(&mut self) {
        self.waiting = None;
    }

    /// The waiting key and its binding, once the rows are in.
    pub(in crate::editor) fn take_ready_key(&mut self) -> Option<(CanonicalKey, Callback)> {
        if self.rows_due() {
            return None;
        }
        self.waiting.take()
    }

    /// Clears `#:pending` on an applied batch: the `Awaiting` half of
    /// "still populating" ends the moment real results (even an empty
    /// batch) land. Leaves `Streaming` untouched: a source drains lines
    /// into `source_batch` continuously, and the source itself (not the arrival of
    /// one particular batch) is what decides when populating ends (its
    /// disconnect, handled by `take_source`).
    fn batch_arrived(&mut self) {
        if matches!(self.population, Population::Awaiting) {
            self.population = Population::Complete;
        }
    }

    /// `picker-push!`: appends `items` and reranks. No token guard here: its
    /// caller, `EditorHostImpl::picker_feed`, has already gone through
    /// [`super::session_for_feed`], so the rows answer the current query.
    pub(in crate::editor) fn push(&mut self, items: Vec<PickerItem>) {
        self.items_from_opener = false;
        self.append(items);
        self.rows_answer(self.feed_token, self.query.text().to_owned());
    }

    /// Appends `items` and reranks: the body of `push`, `new` and
    /// `source_batch`.
    ///
    /// Reranks via [`rerank_keeping_selection`](Self::rerank_keeping_selection),
    /// not a hard reset: a streaming source pushes once per frame, and
    /// snapping back to row 0 on every batch would make a picker the user
    /// is actively scrolling through unnavigable. Safe here specifically
    /// because this only ever appends, so every index a pre-append
    /// `filtered` held still names the same item afterward.
    ///
    /// Exception: the attached source's first batch after a live requery
    /// (`take_supersede`) replaces `items` wholesale instead; see
    /// `AttachedSource::supersedes_rows`'s doc. That's `replace_items`'s
    /// job, not a hand-rolled clear-then-extend here, so it also gets its
    /// row-0 reset.
    fn append(&mut self, items: Vec<PickerItem>) {
        if self.take_supersede() {
            self.replace_items(items);
            return;
        }
        self.batch_arrived();
        self.items.extend(items);
        self.rerank_keeping_selection();
    }

    /// `picker-replace!`: replaces the item list wholesale and reranks, with
    /// the same [`super::session_for_feed`]-guarded contract as `push`, so
    /// the rows answer the current query.
    pub(in crate::editor) fn replace(&mut self, items: Vec<PickerItem>) {
        self.replace_items(items);
        self.rows_answer(self.feed_token, self.query.text().to_owned());
    }

    /// Replaces the item list wholesale and reranks, with the same
    /// `pending`-clearing contract as `append`, but always lands on row `0`
    /// (`rerank`, not `append`'s keep-the-same-item
    /// `rerank_keeping_selection`): every index the pre-replace `filtered`
    /// held names a *different* item (or nothing) once `items` is cleared,
    /// so there is no selection worth trying to preserve. Items are
    /// otherwise append-only; this is the only way to drop stale rows: a
    /// plugin driving `picker-replace!` directly, or `source_batch` clearing
    /// a live requery's stale rows on a no-results exit. Also consumes
    /// `take_supersede`: an explicit replace already *is* the swap a live
    /// requery's first batch would otherwise perform, so that later batch
    /// must append, not replace again.
    fn replace_items(&mut self, items: Vec<PickerItem>) {
        self.items_from_opener = false;
        self.take_supersede();
        self.batch_arrived();
        self.items = items;
        self.forget_rendered();
        self.rerank();
    }

    /// The attached source's lines since the last drain, and whether it has
    /// disconnected: `Editor::drain_picker_source`'s one batch per frame.
    /// No token guard: the session holds its source directly. The rows
    /// answer the feed and the query the source was attached for, which a
    /// keystroke since does not change while that source's stop is still
    /// queued.
    pub(in crate::editor) fn source_batch(&mut self, items: Vec<PickerItem>, disconnected: bool) {
        let Some((feed, query)) = self
            .attached()
            .map(|attached| (attached.feed, attached.query.clone()))
        else {
            return;
        };
        if !items.is_empty() {
            self.append(items);
        } else if disconnected && self.source_supersedes_rows() {
            // A live requery's source that disconnects having delivered
            // nothing (rg exit 1, "no matches") must still drop the previous
            // pattern's rows: `append`'s wholesale-replace-on-first-batch
            // never ran, so `supersedes_rows` is still armed here to say so.
            self.replace_items(Vec::new());
        } else {
            return;
        }
        self.rows_answer(feed, query);
    }

    /// The query `#:render` gets with the rows: a filter session's rows
    /// answer the current query, a live session's the one they were found
    /// for.
    pub(in crate::editor) fn render_query(&self) -> &str {
        match &self.mode {
            PickerMode::Filter => self.query.text(),
            PickerMode::Live { rows_query, .. } => rows_query,
        }
    }

    /// Records that the rows arrived under `feed` and, in a live session,
    /// answer `query`. The rows `#:render` made for another query are
    /// forgotten. A filter session has one feed token and its rows always
    /// answer its query, so nothing changes there.
    fn rows_answer(&mut self, feed: HostToken, query: String) {
        self.rows_feed = feed;
        let PickerMode::Live { rows_query, .. } = &mut self.mode else {
            return;
        };
        if *rows_query != query {
            *rows_query = query;
            self.forget_rendered();
        }
    }

    /// Forgets every row `#:render` made.
    fn forget_rendered(&mut self) {
        if let Some(rendered) = &mut self.rendered {
            rendered.clear();
        }
    }

    /// Attaches a spawned streaming source. A source already attached is
    /// replaced (and thereby killed, via `SpawnedLineSource::drop`) rather
    /// than left running: `picker_source::spawn_source`, this method's one
    /// caller, always reports and takes the outgoing source first, so in
    /// practice this replace fires only as a safety net, never on the live
    /// outgoing source itself. `ok_exit_codes` is `drain_picker_source`'s
    /// allowlist for *this* source, e.g. `rg`'s exit `1` ("no matches").
    ///
    /// `supersedes_rows` is set only for a live session (`self.mode.is_live()`):
    /// its rows always belong to one query, so the next source's
    /// first batch should replace them. A `picker-show!` session driving
    /// `picker-source-spawn!` itself may legitimately spawn a second source
    /// to *add* rows to an already-seeded list, so it keeps `append`'s
    /// ordinary behavior.
    pub(in crate::editor) fn attach_source(
        &mut self,
        source: SpawnedLineSource,
        ok_exit_codes: Vec<i32>,
    ) {
        let supersedes_rows = self.mode.is_live();
        self.items_from_opener = false;
        self.population = Population::Streaming(AttachedSource {
            source,
            ok_exit_codes,
            supersedes_rows,
            feed: self.feed_token,
            query: self.query.text().to_owned(),
        });
    }

    /// Consumes the attached source's `supersedes_rows` flag, if any:
    /// `false` (and a no-op) when nothing is attached or the flag was
    /// already spent. Called only by `append` and `replace_items`.
    fn take_supersede(&mut self) -> bool {
        match &mut self.population {
            Population::Streaming(attached) => {
                std::mem::replace(&mut attached.supersedes_rows, false)
            }
            _ => false,
        }
    }

    pub(in crate::editor) fn source_mut(&mut self) -> Option<&mut SpawnedLineSource> {
        match &mut self.population {
            Population::Streaming(attached) => Some(&mut attached.source),
            _ => None,
        }
    }

    /// Whether the attached source (if any) would still replace `items`
    /// wholesale on its next batch: `source_batch`'s check for a live
    /// requery's source that disconnected before ever delivering one, so it
    /// can clear the previous pattern's now-stale rows itself.
    fn source_supersedes_rows(&self) -> bool {
        self.attached()
            .is_some_and(|attached| attached.supersedes_rows)
    }

    /// Shared read-only half of the `Population::Streaming` match. The
    /// `&mut` accessors (`source_mut`, `take_source`) need their own match
    /// arms to hand back a mutable borrow or move the source out, but every
    /// read-only query below is a one-liner over this.
    fn attached(&self) -> Option<&AttachedSource> {
        match &self.population {
            Population::Streaming(attached) => Some(attached),
            _ => None,
        }
    }

    /// Takes the source out along with its exit-code allowlist (e.g. once
    /// its reader has disconnected and the caller wants to consume it via
    /// `SpawnedLineSource::finish`), leaving `population` at `Complete`,
    /// except when it wasn't `Streaming` to begin with (`Awaiting`, with no
    /// source ever attached, or an already-`Complete` session): a `stop`
    /// call racing a source that was never there, or that already finished,
    /// must not fabricate a "done" transition, so the prior state is put
    /// back untouched and this returns `None`.
    pub(in crate::editor) fn take_source(&mut self) -> Option<(SpawnedLineSource, Vec<i32>)> {
        match std::mem::replace(&mut self.population, Population::Complete) {
            Population::Streaming(attached) => Some((attached.source, attached.ok_exit_codes)),
            other => {
                self.population = other;
                None
            }
        }
    }

    #[cfg(all(test, unix))]
    pub(in crate::editor) fn has_source(&self) -> bool {
        self.attached().is_some()
    }

    /// The attached source's OS pid, for tests that verify kill-on-close
    /// against an independent liveness check rather than the handle's own
    /// state.
    #[cfg(all(test, unix))]
    pub(in crate::editor) fn source_pid_for_test(&self) -> Option<u32> {
        self.attached().map(|attached| attached.source.pid())
    }

    /// Polls the attached source's own OS exit status directly, bypassing
    /// `drain_picker_source` entirely, for a test that must observe a
    /// child having already exited without also triggering the ordinary
    /// disconnect-and-report drain path it's racing against.
    #[cfg(all(test, unix))]
    pub(in crate::editor) fn source_has_exited_for_test(&self) -> bool {
        self.attached()
            .is_some_and(|attached| attached.source.has_exited())
    }

    /// Applies one line key to the query ([`LineInput::edit`]) and, when it
    /// changed the text, requeries. `None` for a key that only moved the
    /// cursor or changed nothing.
    ///
    /// Returns the mode's `on_query_change` callback to fire (`None` for a
    /// non-live session). The caller, not this method, queues it via
    /// `queue_script_call` (see `picker_input`, `input_stack/picker/mod.rs`),
    /// since firing a script callback needs `&mut EditorState`, which a pure
    /// data store has no access to. Bundling the mutation with
    /// the callback it produces, rather than a caller calling a separate
    /// `fire_query_change` afterward on its own, is what makes forgetting
    /// to fire it (or firing it after a mutator that shouldn't, like
    /// `set_query`) a type error instead of a silent desync between the
    /// visible query and a live source.
    #[must_use = "queue this via queue_script_call, or the query-change notification is skipped"]
    pub(in crate::editor) fn edit_query(&mut self, key: CanonicalKey) -> Option<Callback> {
        if self.query.edit(key) != LineEdit::Changed {
            return None;
        }
        self.rerank();
        self.query_changed()
    }

    /// Bulk counterpart of [`edit_query`](Self::edit_query) for a
    /// terminal paste: its whole (already flattened to one line) text in a
    /// single mutation, one `rerank`, and at most one `on_query_change`
    /// callback, rather than one of each per pasted character. `None`
    /// without effect for an empty paste.
    #[must_use = "queue this via queue_script_call, or the query-change notification is skipped"]
    pub(in crate::editor) fn insert_str(&mut self, s: &str) -> Option<Callback> {
        if !self.query.insert_str(s) {
            return None;
        }
        self.rerank();
        self.query_changed()
    }

    /// Shared tail of every query mutator. A filter session's rows answer
    /// the new query, so the rows `#:render` made are forgotten. A live
    /// session's keep theirs until its requery delivers: this returns its
    /// `on_query_change` callback and mints the feed token of the new
    /// query, so `is_pending` reads "still arriving" for the whole
    /// stop/debounce/respawn gap a requery opens ([`Self::requery_out`]),
    /// not just while a source happens to be attached.
    fn query_changed(&mut self) -> Option<Callback> {
        let PickerMode::Live {
            on_query_change, ..
        } = &self.mode
        else {
            self.forget_rendered();
            return None;
        };
        let on_query_change = on_query_change.clone();
        self.feed_token = HostToken::mint();
        Some(on_query_change)
    }

    /// Replaces the query wholesale and reranks. Test-only: production code
    /// changes the query only through the incremental mutators, never
    /// wholesale.
    #[cfg(test)]
    fn set_query(&mut self, query: String) {
        self.query.set(query);
        self.rerank();
    }

    /// Moves `selected` by `delta`, saturating at both ends of `filtered`
    /// with no wraparound, then clamps `scroll` so `selected` stays inside
    /// the `visible_rows`-tall window (`clamp_scroll_to_window`, shared with
    /// `clamp_drawer_scroll`). No-op when `filtered` is empty or
    /// `visible_rows` is `0`. Page moves are simply `delta = ±visible_rows`.
    pub(in crate::editor) fn move_selection(&mut self, delta: isize, visible_rows: usize) {
        if self.filtered.is_empty() {
            return;
        }
        let max = self.filtered.len() - 1;
        self.selected = (self.selected as isize + delta).clamp(0, max as isize) as usize;

        if visible_rows == 0 {
            return;
        }
        self.scroll =
            hume_ui::menu_box::clamp_scroll_to_window(self.selected, self.scroll, visible_rows);
        debug_assert!(self.scroll <= self.selected && self.selected < self.scroll + visible_rows);
    }

    pub(in crate::editor) fn query(&self) -> &str {
        self.query.text()
    }

    /// Byte offset of the edit cursor in [`Self::query`].
    #[cfg(test)]
    pub(in crate::editor) fn query_cursor(&self) -> usize {
        self.query.cursor()
    }

    /// The query's window of `cells` cells around its cursor, scrolled from
    /// the last one ([`LineInput::scroll_window`]).
    pub(in crate::editor) fn scroll_query(&mut self, cells: usize) -> CursorWindow<'_> {
        self.query.scroll_window(cells)
    }

    pub(in crate::editor) fn selected(&self) -> usize {
        self.selected
    }

    pub(in crate::editor) fn scroll(&self) -> usize {
        self.scroll
    }

    /// Number of items currently ranked (i.e. matching the query).
    pub(in crate::editor) fn matched_len(&self) -> usize {
        self.filtered.len()
    }

    /// Total number of items ever pushed, regardless of the current query.
    pub(in crate::editor) fn total_len(&self) -> usize {
        self.items.len()
    }

    /// The `items` indices of up to `list_rows` ranked items starting at
    /// `scroll`: the window the picker panel paints. The selected row's
    /// on-screen position is `selected - scroll`.
    fn visible(&self, list_rows: usize) -> impl Iterator<Item = usize> + '_ {
        self.filtered
            .iter()
            .skip(self.scroll)
            .take(list_rows)
            .map(|&idx| idx as usize)
    }

    /// Display strings of the window of `list_rows`, in ranked order.
    #[cfg(test)]
    pub(in crate::editor) fn window(&self, list_rows: usize) -> impl Iterator<Item = &str> + '_ {
        self.visible(list_rows).map(|idx| self.items[idx].display())
    }

    /// The call that makes the rows in the window of `list_rows` that
    /// `#:render` has not made `budget` cells wide, in on-screen order, with
    /// the [`Self::render_query`] they answer. `None` for a picker without
    /// `#:render`, or when it made every one.
    pub(in crate::editor) fn unrendered(
        &self,
        list_rows: usize,
        budget: usize,
    ) -> Option<RenderCall> {
        self.rendered.as_ref()?.unrendered(
            self.visible(list_rows),
            budget,
            Some(self.render_query()),
            |i| {
                let item = &self.items[i];
                display_item(item.display(), item.payload())
            },
        )
    }

    /// The rows `#:render` made, for [`Editor::render_rows_into`] to store the
    /// rows [`Self::unrendered`] asked for.
    ///
    /// [`Editor::render_rows_into`]: crate::editor::Editor::render_rows_into
    pub(in crate::editor) fn rendered_mut(&mut self) -> &mut RenderedRows {
        self.rendered
            .as_mut()
            .expect("only a picker with #:render asks for rows")
    }

    /// How many rows `#:render` made since the rows were last forgotten.
    #[cfg(test)]
    pub(in crate::editor) fn rendered_count(&self) -> usize {
        self.rendered
            .as_ref()
            .map_or(0, |rendered| rendered.made().flatten().count())
    }

    /// The rows of the window of `list_rows`, `budget` cells wide. With
    /// `#:render`, each is the row it made at that width, `None` until it
    /// has; without, each is the item's display, cut for this call.
    pub(in crate::editor) fn window_rows(
        &self,
        list_rows: usize,
        budget: usize,
    ) -> Vec<Option<Arc<ListRow>>> {
        self.visible(list_rows)
            .map(|idx| match &self.rendered {
                Some(rendered) => rendered.at(idx, budget).cloned(),
                None => Some(Arc::new(
                    ListRow::plain(self.items[idx].display().to_owned()).fit(budget, self.truncate),
                )),
            })
            .collect()
    }

    /// The index in `items` of the selected item, or `None` when nothing
    /// matches.
    pub(in crate::editor) fn selected_index(&self) -> Option<usize> {
        self.filtered.get(self.selected).map(|&idx| idx as usize)
    }

    /// The payload of the item at `index` in `items`.
    pub(in crate::editor) fn payload(&self, index: usize) -> ScriptValue {
        self.items[index].payload()
    }

    /// How `.` replays a pick of the item that was at `index` in `items`
    /// with `payload`: by its text when every item came from the opener's
    /// list (`items_from_opener`), by `payload` otherwise. Any feed clears
    /// `items_from_opener`, so while it holds `index` still names the item.
    pub(in crate::editor) fn picked(&self, index: usize, payload: ScriptValue) -> Picked {
        if self.items_from_opener {
            Picked::Choice(Choice::of(&self.items, index, PickerItem::display))
        } else {
            Picked::Payload(payload)
        }
    }

    /// The payload of the item `choice` names, `None` with no such item.
    /// A re-run `picker-show!` answered by `.` holds only the items it opened
    /// with, which is what a [`Picked::Choice`] was recorded against.
    pub(in crate::editor) fn payload_for(&self, choice: &Choice) -> Option<ScriptValue> {
        choice
            .find(&self.items, PickerItem::display)
            .map(|i| self.items[i].payload())
    }

    /// `#:on-close`, if the picker has one.
    pub(in crate::editor) fn on_close(&self) -> Option<&Callback> {
        self.on_close.as_ref()
    }

    /// The keymap's binding for `key`, if it has one.
    pub(in crate::editor) fn binding_for(&self, key: CanonicalKey) -> Option<&PickerProc> {
        self.keymap
            .iter()
            .find_map(|(bound, binding)| (*bound == key).then_some(binding))
    }

    /// Rebuilds `filtered` from `items`/`query`: the ranking-only half
    /// shared by [`rerank`](Self::rerank) and
    /// [`rerank_keeping_selection`](Self::rerank_keeping_selection); neither
    /// touches `selected`/`scroll` itself.
    fn rebuild_filtered(&mut self) {
        // `mode.is_live()` skips the local fuzzy filter at any query,
        // separately from an empty query, which always takes this branch
        // regardless of liveness: both land here in insertion order by
        // construction: an empty query avoids relying on nucleo's
        // (undocumented) all-equal-score behavior and skips scoring
        // entirely on the dominant streaming-ingest path (empty query while
        // a spawned source drains batches); a live session skips it because
        // the query already selects what the source returns (e.g. `rg`'s
        // own regex match), so a second fuzzy pass over already-matched
        // rows would drop legitimate non-fuzzy hits, `foo.*bar`
        // fuzzy-matching almost nothing it just found.
        if self.query.text().is_empty() || self.mode.is_live() {
            self.filtered.clear();
            self.filtered.extend(0..self.items.len() as u32);
        } else {
            let pattern = self.matcher.parse(self.query.text());
            self.rank_scratch.clear();
            for (idx, item) in self.items.iter().enumerate() {
                if let Some(score) = self.matcher.score(&pattern, item.display()) {
                    self.rank_scratch.push((score, idx as u32));
                }
            }
            // Score descending, tie-break by ascending insertion index:
            // the key is unique (index), so the ordering is deterministic
            // despite `sort_unstable_by_key`, and ties preserve the
            // streamed-source's relative order.
            self.rank_scratch
                .sort_unstable_by_key(|&(score, idx)| (Reverse(score), idx));
            self.filtered.clear();
            self.filtered
                .extend(self.rank_scratch.iter().map(|&(_, idx)| idx));
        }
        debug_assert!(self.filtered.len() <= self.items.len());
    }

    /// Resets `selected`/`scroll` to `0`, used directly by `rerank`, and by
    /// `rerank_keeping_selection`'s fallback when the previously selected
    /// item didn't survive the rebuild: there is no old selection worth
    /// trying to preserve once the ranking (or the query driving it) has
    /// changed meaning.
    fn reset_cursor(&mut self) {
        self.selected = 0;
        self.scroll = 0;
    }

    /// Rebuilds `filtered` and resets the cursor, for an item-list mutation
    /// under a changed set of items (`replace_items`), where the previous
    /// `filtered` no longer names anything reliable.
    fn rerank(&mut self) {
        self.rebuild_filtered();
        self.reset_cursor();
    }

    /// Rebuilds `filtered` like `rerank`, but tries to keep the selection on
    /// the same *item* instead of resetting it, for an item-list mutation
    /// under an unchanged query (`append`), where a source streaming in the
    /// background must not keep yanking the cursor back to the top row every
    /// frame. Falls back to row `0`, same as `rerank`, when the previously
    /// selected item is no longer in `filtered` (e.g. a query already
    /// excluded it and a later batch still doesn't match it).
    ///
    /// Only valid when every index the pre-call `filtered` held still names
    /// the same item afterward, i.e. `items` was purely appended to, never
    /// cleared or reordered. `append` is `self`'s only caller and guarantees
    /// that; a caller that clears `items` first (`replace_items`) uses `rerank`
    /// instead, since a same-index match there would be coincidental, not a
    /// real preserved selection.
    fn rerank_keeping_selection(&mut self) {
        let selected_item = self.filtered.get(self.selected).copied();
        self.rebuild_filtered();
        match selected_item.and_then(|item| self.filtered.iter().position(|&idx| idx == item)) {
            Some(pos) => {
                self.selected = pos;
                self.scroll = self.scroll.min(self.selected);
            }
            None => self.reset_cursor(),
        }
    }
}

#[cfg(test)]
mod tests;

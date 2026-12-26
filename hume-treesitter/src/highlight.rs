use std::ops::Range;
use std::sync::Mutex;

use hume_editing::string_literal::StringLiteral;
use hume_editing::text::BufferText;
use hume_engine::interval_sweep::{SpanSweep, TieBreak};
use hume_engine::theme::{ScopeRegistry, fallback_chain};
use hume_engine::types::ScopeId;
use hume_rope::column::ByteCol;
use hume_rope::offset::{CharOffset, ExclusiveRange};
use streaming_iterator::StreamingIterator;
use tree_sitter::{Query, QueryCursor};

use crate::directives::{PatternDirectives, parse_patterns};
use crate::layers::{SyntaxLayer, SyntaxLayers};
use crate::registry::QuerySkips;

// RopeProvider

/// Feeds rope chunks to tree-sitter query matching as a `TextProvider`.
///
/// Replaces a materialised `Vec<u8>` snapshot: the rope is the single source
/// of truth for buffer bytes.  Node byte ranges are expected to align with the
/// live rope at render time (the editor bakes the tree before each render).
/// `get_byte_slice` returns `None` on an out-of-range request, so a misaligned
/// range degrades to empty text rather than panicking.
///
/// `pub(crate)` so other tree-sitter-driven query matching within this crate
/// (e.g. injection resolution in `injections.rs`) can reuse it instead of
/// duplicating.
pub(crate) struct RopeProvider<'a>(pub(crate) &'a ropey::Rope);

impl<'a> tree_sitter::TextProvider<&'a [u8]> for RopeProvider<'a> {
    type I = std::iter::Map<ropey::iter::Chunks<'a>, fn(&str) -> &[u8]>;

    fn text(&mut self, node: tree_sitter::Node) -> Self::I {
        let slice = self
            .0
            .get_byte_slice(node.start_byte()..node.end_byte())
            .unwrap_or_else(|| self.0.byte_slice(0..0));
        slice.chunks().map(str::as_bytes)
    }
}

/// The chars of `rope` that its `bytes` hold.
pub(crate) fn byte_chars(rope: &ropey::Rope, bytes: Range<usize>) -> ExclusiveRange<CharOffset> {
    ExclusiveRange::new(
        CharOffset::new(rope.byte_to_char(bytes.start)),
        CharOffset::new(rope.byte_to_char(bytes.end)),
    )
}

/// The string literal `node` of `text`, resolved with the chars between its
/// delimiters when its children mark them. A first child at the node's start
/// is the opening delimiter and the content starts past it; any other first
/// child is content and starts it. The content ends the same way at the last
/// child. A node with no children marks no content. `None` for a node that
/// is no quoted string.
fn string_literal(text: &BufferText, node: &tree_sitter::Node) -> Option<StringLiteral> {
    let rope = text.rope();
    let content = node
        .child(0)
        .zip(node.child(node.child_count().saturating_sub(1)));
    let content = content.and_then(|(first, last)| {
        let start = if first.start_byte() == node.start_byte() {
            first.end_byte()
        } else {
            first.start_byte()
        };
        let end = if last.end_byte() == node.end_byte() {
            last.start_byte()
        } else {
            last.end_byte()
        };
        (start <= end).then(|| byte_chars(rope, start..end))
    });
    StringLiteral::resolve(text, byte_chars(rope, node.byte_range()), content)
}

// TreeSitterHighlighter

/// The nodes a `highlights.scm` pattern applies to, by whether the layer's
/// locals make them local: what its `#is?`/`#is-not? local` sets. A
/// highlights pattern takes no other predicate or directive of the engine's.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Locality {
    #[default]
    Any,
    NonLocal,
    LocalOnly,
}

impl Locality {
    /// Whether the pattern applies to a node `local` says is local or not,
    /// asked only when the answer matters.
    fn admits(self, local: impl FnOnce() -> bool) -> bool {
        match self {
            Self::Any => true,
            Self::NonLocal => !local(),
            Self::LocalOnly => local(),
        }
    }
}

impl PatternDirectives for Locality {
    fn local(&mut self, positive: bool) -> Result<(), String> {
        let wanted = if positive {
            Self::LocalOnly
        } else {
            Self::NonLocal
        };
        if *self != Self::Any && *self != wanted {
            return Err("#is? local and #is-not? local never hold together".to_owned());
        }
        *self = wanted;
        Ok(())
    }
}

/// Built-in highlighter that drives one language's compiled tree-sitter
/// highlight query against a parse tree.
///
/// One instance is shared (via `Arc`) across every buffer of a given
/// language and every syntax layer using that language: capture names are
/// interned once, at construction. `layer_highlights_for_line` (below)
/// drives `collect_line_spans` per buffer line, merging captures across all
/// of a buffer's syntax layers before flattening overlaps; `string_literals`
/// drives `collect_strings` for the string literals alone.
///
/// # Byte offsets
///
/// tree-sitter returns *absolute* byte offsets within the full file.
/// `collect_line_spans` converts them to *line-relative* offsets.
pub struct TreeSitterHighlighter {
    query: Query,
    /// Maps tree-sitter capture index → interned scope id (None = ignored).
    capture_scopes: Vec<Option<ScopeId>>,
    /// Per pattern, the nodes it applies to.
    localities: Vec<Locality>,
    /// The indices of the captures an enabled pattern names `string` or one
    /// of its subscopes.
    string_captures: Vec<u32>,
    /// Reused query cursor: tree-sitter recommends reuse to amortise its
    /// internal allocation. `Mutex` because renders run through a shared
    /// `&TreeSitterHighlighter`; never contended in practice (rendering is
    /// single-threaded and layers are queried sequentially).
    cursor: Mutex<QueryCursor>,
}

impl TreeSitterHighlighter {
    /// Create a provider from a query compiled once per grammar bundle and
    /// shared by every buffer's highlighting, so `highlights.scm` is not
    /// re-parsed per buffer open. A pattern using an engine predicate or
    /// directive other than `#is?`/`#is-not? local` is skipped, its error in
    /// `source` pushed to `skips.patterns`. A capture the registry refuses
    /// emits no span and is pushed to `skips.captures`.
    pub(crate) fn new(
        mut query: Query,
        source: &str,
        registry: &mut ScopeRegistry,
        skips: &mut QuerySkips,
    ) -> Self {
        let patterns = parse_patterns(&mut query, source, &mut skips.patterns);
        let string_captures = query
            .capture_names()
            .iter()
            .enumerate()
            .filter(|&(idx, name)| {
                patterns.captures(idx) && fallback_chain(name).any(|scope| scope == "string")
            })
            .map(|(idx, _)| idx as u32)
            .collect();
        let localities = patterns.parsed;
        // Leading-underscore captures (e.g. `@_f`, `@_lib`) are the queries'
        // convention for pattern-internal predicate helpers, never meant to
        // be styled, so map them to `None` so they never emit a span.
        let capture_scopes: Vec<Option<ScopeId>> = query
            .capture_names()
            .iter()
            .map(|name| {
                if name.starts_with('_') {
                    return None;
                }
                skips.intern(registry, name, name)
            })
            .collect();
        Self {
            query,
            capture_scopes,
            localities,
            string_captures,
            cursor: Mutex::new(QueryCursor::new()),
        }
    }

    /// Whether an enabled pattern of the query captures strings.
    pub fn marks_strings(&self) -> bool {
        !self.string_captures.is_empty()
    }

    /// Append the string literals `layer` holds in the bytes `window` of
    /// `text` to `out`, whole even where they cross its edges.
    fn collect_strings(
        &self,
        layer: &SyntaxLayer,
        text: &BufferText,
        window: Range<usize>,
        out: &mut Vec<StringLiteral>,
    ) {
        let mut cursor = self.cursor.lock().expect("query cursor lock poisoned");
        cursor.set_byte_range(window);
        let mut matches = cursor.matches(
            &self.query,
            layer.tree.root_node(),
            RopeProvider(text.rope()),
        );
        while let Some(m) = matches.next() {
            out.extend(
                m.captures()
                    .iter()
                    .filter(|capture| self.string_captures.contains(&capture.index))
                    .filter_map(|capture| string_literal(text, &capture.node)),
            );
        }
    }

    /// Append `layer`'s raw (line-relative) highlight intervals for the
    /// line starting at `line_start` into `sweep`, ranked by the layer's
    /// depth. Does not flatten overlaps; the caller merges every layer
    /// covering the line before flattening once.
    ///
    /// A capture whose pattern's `#is?`/`#is-not? local` disagrees with the
    /// layer's locals is left out. Each resolved local reference starting on
    /// the line follows the captures with its definition's highlight, so it
    /// wins the same-range tiebreak over the captures of its node.
    ///
    /// Uses `cursor.captures()` (not `matches()`): the highlight queries rely
    /// on later patterns overriding earlier ones for the *same* node, e.g.
    /// a catch-all `(symbol) @variable` followed by a more specific
    /// `(list . (symbol) @keyword)`. `matches()` yields matches ordered by
    /// each match's root node, so a list-rooted `@keyword` match (root at
    /// the opening paren) is emitted before the symbol-rooted `@variable`
    /// match nested inside it, and the sweep's `TieBreak::LastPushed`
    /// then picks `@variable`, losing every keyword/function capture. `captures()` yields captures ordered by
    /// node position with pattern order as the same-position tiebreak,
    /// the precedence the queries are written for.
    pub(crate) fn collect_line_spans(
        &self,
        layer: &SyntaxLayer,
        rope: &ropey::Rope,
        line_start: usize,
        window: Range<usize>,
        sweep: &mut SpanSweep<u8>,
    ) {
        let mut cursor = self.cursor.lock().expect("query cursor lock poisoned");
        cursor.set_byte_range(window.clone());

        let root = layer.tree.root_node();
        // A capture node can start before the window or run past it, onto
        // later lines too (markdown fenced blocks, paragraphs);
        // `set_byte_range` only filters which nodes match, it does not clip a
        // matched node. Cut to the window, so a span is a range of its own
        // line and a caller slicing the line by it stays inside.
        let mut push = |abs_start: usize, abs_end: usize, scope: ScopeId| {
            let start = abs_start.max(window.start);
            let end = abs_end.min(window.end);
            if start < end {
                let bytes = ExclusiveRange::new(
                    ByteCol::new(start - line_start),
                    ByteCol::new(end - line_start),
                );
                sweep.push(bytes, layer.depth, scope);
            }
        };
        let mut captures = cursor.captures(&self.query, root, RopeProvider(rope));
        while let Some((m, capture_index)) = captures.next() {
            let cap = m.captures()[*capture_index];
            let Some(scope) = self
                .capture_scopes
                .get(cap.index as usize)
                .copied()
                .flatten()
            else {
                continue;
            };
            let node = cap.node;
            if !self.localities[m.pattern_index]
                .admits(|| layer.locals.is_local(node.start_byte(), node.end_byte()))
            {
                continue;
            }
            push(node.start_byte(), node.end_byte(), scope);
        }
        for (range, scope) in layer.locals.references_in(window.start, window.end) {
            push(range.start, range.end, scope);
        }
    }
}

/// The string literals reaching into the chars `window` of `text` that the
/// highlight queries of the layers parsed over them capture, whole even
/// where they reach past it, in no particular order. The query walks only
/// the nodes over `window`, so a narrow one is cheap on a long line.
pub fn string_literals(
    layers: &SyntaxLayers,
    text: &BufferText,
    window: ExclusiveRange<CharOffset>,
) -> Vec<StringLiteral> {
    let mut out = Vec::new();
    let bytes = text.char_to_byte(window.start)..text.char_to_byte(window.end);
    for layer in layers.covering_bytes(bytes.clone()) {
        let highlighter = &layer.bundle.highlighter;
        if highlighter.marks_strings() {
            highlighter.collect_strings(layer, text, bytes.clone(), &mut out);
        }
    }
    out
}

/// Build sorted, non-overlapping highlight spans for the bytes `window` of
/// `line_idx`, each cut to it, across every syntax layer that covers the
/// line.
///
/// Collects each covering layer's raw captures, ranked by the layer's depth,
/// then flattens them once through `sweep`, the caller's to reuse across
/// lines. The deepest layer wins, whichever layer was collected first, and
/// within one depth the last capture collected.
///
/// Every call runs the query from the tree root, clipped by
/// `set_byte_range` to the window, rather than batching one query per
/// viewport. That keeps this a pure function of `(tree, rope, line,
/// window)`; batching, even hidden behind this same signature, would add a
/// fill-before-read protocol that every caller inherits. Starting the query
/// below the root is not an option either: patterns rooted at ancestor
/// nodes stop matching. The window bounds the captures and what is
/// flattened; the query cursor still steps every child of each node it
/// descends, so a line that is one flat node of many children costs a step
/// per child whatever the window.
pub fn layer_highlights_for_line(
    layers: &SyntaxLayers,
    line_idx: hume_rope::line::ContentLine,
    window: ExclusiveRange<ByteCol>,
    rope: &ropey::Rope,
    sweep: &mut SpanSweep<u8>,
    out: &mut Vec<(ExclusiveRange<ByteCol>, ScopeId)>,
) {
    let (line, covering) = layers.covering_line(rope, line_idx);
    // Cut to the line's content, its newline excluded. An empty byte range
    // is tree-sitter's "no range": the whole tree.
    let Some(window) = window.intersection(hume_rope::lines::line_bytes(rope, line_idx)) else {
        return;
    };
    let window = line.start + window.start.index()..line.start + window.end.index();
    for layer in covering {
        layer
            .bundle
            .highlighter
            .collect_line_spans(layer, rope, line.start, window.clone(), sweep);
    }

    sweep.flatten_into(TieBreak::LastPushed, out);
}

#[cfg(test)]
mod tests;

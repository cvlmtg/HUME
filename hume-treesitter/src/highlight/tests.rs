use super::*;
use crate::test_support::fixture_highlights;

fn s(n: u16) -> ScopeId {
    ScopeId(n)
}

/// Run the shared sweep (`hume_engine::interval_sweep`) the same way
/// `layer_highlights_for_line` does (`TieBreak::LastPushed`),
/// with every interval at depth 0
/// (single-layer, as with no injections). `d()` below builds
/// multi-depth input for the depth-priority tests. Pins tree-sitter's
/// depth-priority *semantics* against the shared implementation. This crate
/// does not own the sweep algorithm.
fn run(raw: Vec<(usize, usize, ScopeId)>) -> Vec<(usize, usize, ScopeId)> {
    run_d(raw.into_iter().map(|(a, b, c)| (a, b, c, 0)).collect())
}

fn run_d(raw: Vec<(usize, usize, ScopeId, u8)>) -> Vec<(usize, usize, ScopeId)> {
    let mut sweep = SpanSweep::default();
    for (start, end, scope, depth) in raw {
        sweep.push(bytes(start, end), depth, scope);
    }
    let mut out = Vec::new();
    sweep.flatten_into(TieBreak::LastPushed, &mut out);
    out.into_iter()
        .map(|(range, scope)| (range.start.index(), range.end.index(), scope))
        .collect()
}

fn bytes(start: usize, end: usize) -> ExclusiveRange<ByteCol> {
    ExclusiveRange::new(ByteCol::new(start), ByteCol::new(end))
}

#[test]
fn inner_wins_non_shared_start() {
    // Outer @string [0,8), inner @string.escape [5,7). The inner must be
    // emitted.
    let got = run(vec![(0, 8, s(0)), (5, 7, s(1))]);
    assert_eq!(got, vec![(0, 5, s(0)), (5, 7, s(1)), (7, 8, s(0))]);
}

#[test]
fn inner_wins_shared_start() {
    // Shared start: outer [0,10), inner [0,4): inner wins its region.
    let got = run(vec![(0, 10, s(0)), (0, 4, s(1))]);
    assert_eq!(got, vec![(0, 4, s(1)), (4, 10, s(0))]);
}

#[test]
fn disjoint_gap_preserved() {
    // Two disjoint intervals; uncovered gap has no output.
    let got = run(vec![(0, 3, s(0)), (5, 8, s(1))]);
    assert_eq!(got, vec![(0, 3, s(0)), (5, 8, s(1))]);
}

#[test]
fn three_level_nesting() {
    // [0,20) A, [5,15) B, [8,10) C: each level wins its region.
    let got = run(vec![(0, 20, s(0)), (5, 15, s(1)), (8, 10, s(2))]);
    assert_eq!(
        got,
        vec![
            (0, 5, s(0)),
            (5, 8, s(1)),
            (8, 10, s(2)),
            (10, 15, s(1)),
            (15, 20, s(0)),
        ]
    );
}

#[test]
fn partial_overlap_last_started_wins() {
    // A=[0,5), B=[3,8): overlapping, not nested.  In the overlap region
    // [3,5) B started last so it wins; B continues alone in [5,8).
    let got = run(vec![(0, 5, s(0)), (3, 8, s(1))]);
    assert_eq!(got, vec![(0, 3, s(0)), (3, 8, s(1))]);
}

#[test]
fn identical_ranges_last_pushed_wins() {
    // Two captures of the same byte range: last-opened (s(1)) wins entirely.
    let got = run(vec![(0, 5, s(0)), (0, 5, s(1))]);
    assert_eq!(got, vec![(0, 5, s(1))]);
}

#[test]
fn same_start_three_way_tie_resolves_by_seq() {
    // Three captures share a start byte with distinct ends and distinct
    // scopes. The highest-seq (last-captured) interval must win at byte
    // 0; as it and the middle one end, each remaining interval takes over
    // in seq order. `sort_unstable_by` does not guarantee tie order by
    // API contract; the explicit `seq` field makes this deterministic
    // rather than an accident of the current sort implementation.
    let got = run(vec![(0, 5, s(0)), (0, 8, s(1)), (0, 6, s(2))]);
    assert_eq!(got, vec![(0, 6, s(2)), (6, 8, s(1))]);
}

#[test]
fn a_second_line_sees_none_of_the_first_ones_spans() {
    // `Syntax` reuses one sweep across lines and frames.
    let mut sweep = SpanSweep::default();
    let mut out = Vec::new();

    sweep.push(bytes(0, 3), 0u8, s(0));
    sweep.flatten_into(TieBreak::LastPushed, &mut out);
    assert_eq!(out, vec![(bytes(0, 3), s(0))]);

    out.clear();
    sweep.push(bytes(10, 12), 0, s(1));
    sweep.flatten_into(TieBreak::LastPushed, &mut out);
    assert_eq!(out, vec![(bytes(10, 12), s(1))]);
}

#[test]
fn three_segment_chain_merges_into_one() {
    // Same scope, three adjacent segments: [0,2)+[2,5)+[5,9) → one [0,9).
    // Exercises the dedup_by merge pass over more than one join.
    let got = run(vec![(0, 2, s(0)), (2, 5, s(0)), (5, 9, s(0))]);
    assert_eq!(got, vec![(0, 9, s(0))]);
}

// ── Depth priority (multi-layer / injections) ────────────────────────────

#[test]
fn deeper_layer_wins_regardless_of_collection_order() {
    // A depth-0 (root) span [0,10) fully contains a depth-2 (nested
    // injection) span [3,7), collected in REVERSE depth order (the
    // depth-2 entry pushed into `raw` before the depth-0 one), simulating
    // a nested injection gathered ahead of its shallower parent. The
    // deeper span must still win its region regardless of collection order.
    let got = run_d(vec![(3, 7, s(2), 2), (0, 10, s(0), 0)]);
    assert_eq!(got, vec![(0, 3, s(0)), (3, 7, s(2)), (7, 10, s(0))]);
}

#[test]
fn shallower_layer_started_later_still_loses_to_deeper() {
    // Depth-1 span [0,10) started AFTER (higher seq) a depth-3 span
    // [2,5) in collection order. Plain seq-order priority (pre-depth-
    // aware flattening) would have picked the depth-1 span at [2,5)
    // since it has the higher seq; depth must win instead.
    let got = run_d(vec![(2, 5, s(3), 3), (0, 10, s(1), 1)]);
    assert_eq!(got, vec![(0, 2, s(1)), (2, 5, s(3)), (5, 10, s(1))]);
}

// ── Locals ─────────────────────────────────────────────────────────────────

const RUST_LOCALS: &str = "(function_item) @local.scope
(parameter pattern: (identifier) @local.definition.variable.parameter)
(identifier) @local.reference
";

/// Each highlighted piece of `text`'s first line, as `(text, scope)`, under
/// rust's `highlights` and `locals`, and the registry its scopes are in.
fn rust_spans(
    highlights: &str,
    locals: &str,
    text: &str,
) -> (Vec<(String, ScopeId)>, ScopeRegistry) {
    let line = text.strip_suffix('\n').unwrap_or(text);
    rust_spans_in(highlights, locals, text, 0..line.len())
}

/// [`rust_spans`] for the bytes `window` of the line alone.
fn rust_spans_in(
    highlights: &str,
    locals: &str,
    text: &str,
    window: std::ops::Range<usize>,
) -> (Vec<(String, ScopeId)>, ScopeRegistry) {
    use hume_core::OptionalQuery;
    use hume_engine::providers::SyntaxSource;

    test_fixtures::require_grammars(&["rust"]);
    let mut registry = ScopeRegistry::new();
    let bundle = crate::test_support::make_bundle_in(
        "rust",
        "tree_sitter_rust",
        highlights,
        &[(OptionalQuery::Locals, locals)],
        &mut registry,
    );
    let (syntax, buffer) = crate::test_support::syntax_with(bundle, text);
    let mut out = Vec::new();
    syntax.spans_in(
        hume_rope::line::ContentLine::new(0),
        bytes(window.start, window.end),
        buffer.rope(),
        &mut out,
    );
    let spans = out
        .into_iter()
        .map(|(range, scope)| (text[range.as_byte_range()].to_owned(), scope))
        .collect();
    (spans, registry)
}

fn piece(text: &str, scope: ScopeId) -> (String, ScopeId) {
    (text.to_owned(), scope)
}

#[test]
fn a_reference_takes_its_definitions_highlight_and_the_definition_keeps_its_own() {
    let (spans, mut registry) = rust_spans(
        "(identifier) @variable",
        RUST_LOCALS,
        "fn f(a: u8) -> u8 { a }\n",
    );
    let variable = registry.intern("variable");
    let parameter = registry.intern("variable.parameter");
    assert_eq!(
        spans,
        [
            piece("f", variable),
            piece("a", variable),
            piece("a", parameter)
        ]
    );
}

#[test]
fn an_is_not_local_pattern_skips_local_nodes() {
    let (spans, mut registry) = rust_spans(
        "((identifier) @constant (#is-not? local))",
        "(parameter pattern: (identifier) @local.definition)\n(identifier) @local.reference\n",
        "fn f(a: u8) -> u8 { a + b }\n",
    );
    let constant = registry.intern("constant");
    assert_eq!(spans, [piece("f", constant), piece("b", constant)]);
}

#[test]
fn an_is_local_pattern_applies_only_to_local_nodes() {
    let (spans, mut registry) = rust_spans(
        "((identifier) @keyword (#is? local))",
        "(parameter pattern: (identifier) @local.definition)\n(identifier) @local.reference\n",
        "fn f(a: u8) -> u8 { a + b }\n",
    );
    let keyword = registry.intern("keyword");
    assert_eq!(spans, [piece("a", keyword), piece("a", keyword)]);
}

#[test]
fn each_injected_layer_resolves_its_references_in_itself() {
    use hume_core::OptionalQuery;
    use hume_engine::providers::SyntaxSource;

    test_fixtures::require_grammars(&["markdown", "rust"]);
    let mut registry = ScopeRegistry::new();
    let rust = crate::test_support::make_bundle_in(
        "rust",
        "tree_sitter_rust",
        "",
        &[(OptionalQuery::Locals, RUST_LOCALS)],
        &mut registry,
    );
    let langs = std::sync::Arc::new(crate::registry::GrammarSnapshot::from_iter([(
        "rust".to_owned(),
        rust,
    )]));
    let source = "```rust\nfn f(a: u8) -> u8 { a }\n```\n\n```rust\nfn g() -> u8 { a }\n```\n";
    let text = hume_editing::text::BufferText::from(source);
    let syntax =
        crate::syntax::Syntax::attach_sync(crate::test_support::fixture_markdown(), &text, &langs);
    let parameter = registry.intern("variable.parameter");
    let parameter_on = |line: usize| {
        let mut out = Vec::new();
        syntax.spans_in(
            hume_rope::line::ContentLine::new(line),
            hume_rope::lines::line_bytes(text.rope(), hume_rope::line::ContentLine::new(line)),
            text.rope(),
            &mut out,
        );
        out.iter().any(|&(_, scope)| scope == parameter)
    };
    assert!(parameter_on(1), "the use in the first block resolves");
    assert!(!parameter_on(5), "the second block sees no definition of a");
}

#[test]
fn a_refused_capture_is_unstyled_and_reported() {
    use hume_core::OptionalQuery;

    test_fixtures::require_grammars(&["rust"]);
    let highlights = "(function_item name: (identifier) @function.new)
(primitive_type) @type
((identifier) @variable.local (#is? local))
";
    let locals = "(function_item) @local.scope
(parameter pattern: (identifier) @local.definition.brand.new)
(identifier) @local.reference
";
    let mut registry = ScopeRegistry::new();
    let type_scope = registry.intern("type");
    let local_scope = registry.intern("variable.local");
    registry.fill_to_limit();
    let (bundle, skipped) = crate::test_support::compile_bundle(
        "rust",
        "tree_sitter_rust",
        highlights,
        &[(OptionalQuery::Locals, locals)],
        &mut registry,
    );
    let limit = "too many distinct scope names in this session (limit 65280)";
    let skips: Vec<String> = skipped.iter().map(ToString::to_string).collect();
    assert_eq!(
        skips,
        [
            format!("highlights.scm: @function.new: {limit}; the capture is left unstyled"),
            format!(
                "locals.scm: @local.definition.brand.new: {limit}; the capture is left unstyled"
            ),
        ]
    );

    use hume_engine::providers::SyntaxSource;
    let text = "fn main(x: u8) { x }\n";
    let (syntax, buffer) = crate::test_support::syntax_with(bundle, text);
    let mut out = Vec::new();
    syntax.spans_in(
        hume_rope::line::ContentLine::new(0),
        hume_rope::lines::line_bytes(buffer.rope(), hume_rope::line::ContentLine::new(0)),
        buffer.rope(),
        &mut out,
    );
    let spans: Vec<(String, ScopeId)> = out
        .into_iter()
        .map(|(range, scope)| (text[range.as_byte_range()].to_owned(), scope))
        .collect();
    // Both `x`s are local because the refused definition kept its role; a
    // discarded definition would make neither one local.
    assert_eq!(
        spans,
        [
            piece("x", local_scope),
            piece("u8", type_scope),
            piece("x", local_scope)
        ]
    );
}

/// `alpha` the parameter is bytes 5..10 and its use 24..29, with a `u8` at
/// 12..14 and at 19..21. A window gets the spans inside it, each cut to it:
/// a capture and a reference it starts or ends inside keep the part it holds.
#[test]
fn a_window_of_a_line_gets_its_own_spans_cut_to_it() {
    let text = "fn f(alpha: u8) -> u8 { alpha }\n";
    let highlights = "(identifier) @variable\n(primitive_type) @type\n";
    let (spans, mut registry) = rust_spans_in(highlights, RUST_LOCALS, text, 7..27);
    let variable = registry.intern("variable");
    let ty = registry.intern("type");
    let parameter = registry.intern("variable.parameter");
    assert_eq!(
        spans,
        [
            piece("pha", variable),
            piece("u8", ty),
            piece("u8", ty),
            piece("alp", parameter)
        ]
    );

    let (spans, _) = rust_spans_in(highlights, RUST_LOCALS, text, 26..31);
    assert_eq!(spans, [piece("pha", parameter)]);
}

/// What [`string_literals`] gives over the chars `window` of `source` parsed
/// by the `name` grammar with `highlights` as its highlight query, as sorted
/// `(quote, open, close)` triples.
fn strings_in(
    name: &str,
    symbol: &str,
    highlights: &str,
    source: &str,
    (start, end): (usize, usize),
) -> Vec<Literal> {
    test_fixtures::require_grammars(&[name]);
    let (bundle, _) = crate::test_support::compile_bundle(
        name,
        symbol,
        highlights,
        &[],
        &mut ScopeRegistry::new(),
    );
    let (syntax, text) = crate::test_support::syntax_with(bundle, source);
    let chars = |quotes: ExclusiveRange<CharOffset>| (quotes.start.index(), quotes.end.index());
    let mut got: Vec<Literal> = string_literals(
        syntax.layers().expect("a committed tree"),
        &text,
        ExclusiveRange::new(CharOffset::new(start), CharOffset::new(end)),
    )
    .into_iter()
    .map(|literal| {
        (
            literal.quote(),
            chars(literal.open()),
            chars(literal.close()),
        )
    })
    .collect();
    got.sort_unstable();
    got
}

/// A string literal's quote char and the `(start, end)` chars of its opening
/// and closing quotes.
type Literal = (char, (usize, usize), (usize, usize));

#[test]
fn string_literals_are_the_strings_the_highlights_capture_by_their_quotes() {
    let got = strings_in(
        "rust",
        "tree_sitter_rust",
        &fixture_highlights("rust"),
        "let s = \"a\\\"b\"; let t = r#\"x\"y\"#;\n",
        (0, 34),
    );
    assert_eq!(got, [('"', (8, 9), (13, 14)), ('"', (26, 27), (30, 31))]);
}

#[test]
fn a_window_inside_a_string_gives_only_the_string_holding_it() {
    let got = strings_in(
        "rust",
        "tree_sitter_rust",
        &fixture_highlights("rust"),
        "let s = \"a\\\"b\"; let t = r#\"x\"y\"#;\n",
        (28, 29),
    );
    assert_eq!(got, [('"', (26, 27), (30, 31))]);
}

#[test]
fn string_literals_hold_a_quoted_html_attribute_value() {
    let got = strings_in(
        "html",
        "tree_sitter_html",
        &fixture_highlights("html"),
        "<p title='a\\'b'></p>\n",
        (0, 20),
    );
    assert_eq!(got, [('\'', (9, 10), (12, 13))]);
}

#[test]
fn a_string_reaching_past_the_chars_asked_for_is_whole() {
    let got = strings_in(
        "rust",
        "tree_sitter_rust",
        &fixture_highlights("rust"),
        "let s = \"a\nb\";\n",
        (0, 10),
    );
    assert_eq!(got, [('"', (8, 9), (12, 13))]);
}

#[test]
fn a_string_subscope_capture_is_a_string() {
    let got = strings_in(
        "rust",
        "tree_sitter_rust",
        "(string_literal) @string.special\n",
        "let s = \"a\";\n",
        (0, 12),
    );
    assert_eq!(got, [('"', (8, 9), (10, 11))]);
}

#[test]
fn a_query_capturing_no_strings_gives_none() {
    let got = strings_in(
        "rust",
        "tree_sitter_rust",
        "(identifier) @variable\n",
        "let s = \"a\";\n",
        (0, 12),
    );
    assert_eq!(got, []);
}

#[test]
fn string_literals_come_only_from_the_chars_asked_for() {
    let source = "let s = \"a\";\nlet t = \"b\";\nlet u = \"c\";\n";
    let got = strings_in(
        "rust",
        "tree_sitter_rust",
        &fixture_highlights("rust"),
        source,
        (13, 26),
    );
    assert_eq!(got, [('"', (21, 22), (23, 24))]);
}

#[test]
fn a_triple_quoted_string_s_quotes_are_all_three_runs() {
    let got = strings_in(
        "python",
        "tree_sitter_python",
        &fixture_highlights("python"),
        "s = \"\"\"abc\"\"\"\n",
        (0, 13),
    );
    assert_eq!(got, [('"', (4, 7), (10, 13))]);
}

#[test]
fn an_empty_string_s_quotes_are_side_by_side() {
    let got = strings_in(
        "python",
        "tree_sitter_python",
        &fixture_highlights("python"),
        "u = \"\"\n",
        (0, 6),
    );
    assert_eq!(got, [('"', (4, 5), (5, 6))]);
}

#[test]
fn a_docstring_asked_for_on_its_middle_line_is_whole() {
    let got = strings_in(
        "python",
        "tree_sitter_python",
        &fixture_highlights("python"),
        "w = \"\"\"\nline\n\"\"\"\n",
        (8, 13),
    );
    assert_eq!(got, [('"', (4, 7), (13, 16))]);
}

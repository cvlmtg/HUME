// core:git-diff: end-to-end plugin tests.
//
// Loads the real, multi-file `runtime/plugins/core/git-diff/plugin.scm`
// against the repo's actual `runtime/` tree (`RealRuntimeDirs`, the same
// approach `lsp_hover.rs`/`lsp_packaging.rs` use for `core:lsp`, another
// multi-file plugin). A real `git` subprocess does the fetching, and
// assertions read the Rust-side decoration stores the plugin's setter calls
// land in, never the plugin's own Scheme-internal state (there is no clean
// seam to reach that from Rust; see `plugin-architecture.md`'s module
// isolation rule).
//
// Every expected sign/line/span below is derived by
// hand from the committed-vs-buffer text each fixture sets up, never by
// calling `diff-buffer-lines` in the test itself.

use super::*;

use std::path::{Path, PathBuf};

use super::super::render_snapshot::render_to_styled_string;
use hume_grid::Rect;
use hume_rope::offset::ExclusiveRange;

const SOURCE: &str = "git-diff";

/// Writes `content` to `<dir>/<name>` and commits it. The working tree is
/// left holding `content` (git commit never touches the tree), so a test
/// that wants a dirty (uncommitted) buffer writes over it again afterward.
fn commit_file(dir: &Path, name: &str, content: &str, msg: &str) {
    std::fs::write(dir.join(name), content).unwrap();
    git(dir, &["add", name]);
    git(dir, &["commit", "-q", "-m", msg]);
}

/// Fresh repo, `<dir>/<name>` holding `content`, committed then checked out
/// onto `branch`. Collapses the repeated "init, commit, checkout -b" fixture
/// setup across the branch-tracking tests below. The returned `TempDir` must
/// stay alive (its `Drop` removes the repo) for as long as `path` is used.
fn commit_and_checkout(name: &str, content: &str, branch: &str) -> (tempfile::TempDir, PathBuf) {
    let repo = tempfile::tempdir().unwrap();
    git_init(repo.path());
    commit_file(repo.path(), name, content, "v1");
    // Explicit branch name: never rely on the ambient git version's
    // configured default branch name (`main` vs `master`).
    git(repo.path(), &["checkout", "-q", "-b", branch]);
    let path = repo.path().join(name);
    (repo, path)
}

/// Loads the real `core:git-diff` plugin eagerly against the repo's actual
/// `runtime/` tree. `guard` must outlive every assertion: its data
/// directory is the editor's and its runtime directory is what makes
/// `git-diff`'s `manifest.scm`/`*.scm` siblings resolvable at all.
fn setup(tmp: &Path, config_expr: Option<&str>) -> (Editor, RealRuntimeDirs) {
    setup_with_source(tmp, config_expr, "")
}

/// [`setup`], then `extra` evaluated in the same Scheme host, so it can define
/// commands that call into the loaded plugin.
fn setup_with_source(
    tmp: &Path,
    config_expr: Option<&str>,
    extra: &str,
) -> (Editor, RealRuntimeDirs) {
    let load_git_diff = match config_expr {
        Some(cfg) => eager_load_source("core:git-diff", Some(cfg)),
        None => eager_load_source("core:git-diff", None),
    };
    setup_with_init(tmp, &format!("{load_git_diff}\n{extra}"))
}

/// `core:git-diff` declared lazily with only its two typed commands as triggers,
/// so a buffer opened before the first of them runs never sees `on-buffer-open`.
fn setup_lazy_on_typed_commands(tmp: &Path) -> (Editor, RealRuntimeDirs) {
    setup_with_init(
        tmp,
        r#"(declare-plugin! "core:git-diff" #:typed-commands '("toggle-git-signs" "toggle-inline-diff"))
           (load-plugin! "core:git-diff")"#,
    )
}

/// An editor whose `init.scm` loads `core:stdlib`, then evaluates `source`.
fn setup_with_init(tmp: &Path, source: &str) -> (Editor, RealRuntimeDirs) {
    let guard = RealRuntimeDirs::new();
    let mut ed = Editor::open(
        None,
        crate::editor::run::HEADLESS_TERMINAL,
        no_op_wake(),
        guard.dirs(),
        test_cwd(),
    )
    .unwrap();
    let mut host = new_host(&ed);
    // core:git-diff's config validation depends on core:stdlib (see
    // plugin.scm's header); load it first, same as the shipped init.scm.example.
    let load = format!("(load-plugin! \"core:stdlib\")\n{source}");
    eval_with_real_host(&mut ed, &mut host, &load, tmp);
    ed.scripting = Some(host);
    (ed, guard)
}

/// Same as `setup`, but also places `"custom:git-branch"` in the statusline
/// config: `branch.scm`'s fetch is gated on the element being placed (see
/// README's "Branch tracking"), so every branch-tracking test below needs
/// this.
fn setup_with_git_branch(tmp: &Path) -> (Editor, RealRuntimeDirs) {
    setup_with_git_branch_config(tmp, None)
}

/// [`setup_with_git_branch`] with a `#:config` expression for `core:git-diff`.
fn setup_with_git_branch_config(
    tmp: &Path,
    config_expr: Option<&str>,
) -> (Editor, RealRuntimeDirs) {
    let (mut ed, guard) = setup(tmp, config_expr);
    let mut host = ed.scripting.take().expect("setup() installs a host");
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(set-option! "statusline" (hashmap (make-default-comparator) 'left '("custom:git-branch") 'center '() 'right '()))"#,
        tmp,
    );
    ed.scripting = Some(host);
    (ed, guard)
}

/// Opens `path` as a real, file-backed buffer and returns its id.
fn open(ed: &mut Editor, path: &Path) -> BufferId {
    ed.execute_typed("e", Some(path.to_str().unwrap())).unwrap();
    ed.focused_buffer_id()
}

/// Settles until a debounced refresh has started its background `git` job and
/// has not yet drained its result: the moment a close is meant to race.
fn settle_until_fetch_in_flight(ed: &mut Editor) {
    poll_until(ed, Editor::settle, |ed| {
        !ed.state.config.async_jobs.is_empty()
    });
}

/// `signs_for(SOURCE, bid)` as line numbers, sorted by line: the shape a fixture's hand-derived
/// expectation can be written against directly.
fn signs(ed: &Editor, bid: BufferId) -> Vec<(usize, String, String)> {
    let mut v: Vec<_> = ed
        .state
        .config
        .decorations
        .signs_for(SOURCE, bid)
        .iter()
        .map(|e| {
            (
                e.line.index(),
                e.text.to_string(),
                scope_name(ed, e.scope).to_string(),
            )
        })
        .collect();
    v.sort_by_key(|(line, ..)| *line);
    v
}

/// `line_backgrounds_for(SOURCE, bid)`, remapped to line numbers and sorted.
fn line_bgs(ed: &Editor, bid: BufferId) -> Vec<(usize, String)> {
    line_background_pairs(ed, SOURCE, bid)
}

/// One virtual line remapped for assertions: `(line, before, text, scope, segments)`.
type VLine = (
    usize,
    bool,
    String,
    Option<String>,
    Vec<(usize, usize, String)>,
);

/// `virtual_lines_for(SOURCE, bid)`, remapped to `(line, before, text,
/// scope, segments)` and sorted. `scope`/segment scopes resolve back to
/// names via the registry. `SOURCE`'s entries always carry an explicit
/// scope, so this never actually reads the `ui.virtual` fallback, but the
/// `Option` return shape is kept so a fixture asserting `None` would still
/// be meaningful if one is ever added.
fn vlines(ed: &Editor, bid: BufferId) -> Vec<VLine> {
    vlines_in(ed, bid, SOURCE)
}

fn vlines_in(ed: &Editor, bid: BufferId, source: &str) -> Vec<VLine> {
    let mut v: Vec<_> = ed
        .state
        .config
        .decorations
        .virtual_lines_for(source, bid)
        .iter()
        .map(|e| {
            (
                e.line.index(),
                e.side == hume_core::Side::Before,
                e.content.text().to_string(),
                Some(scope_name(ed, e.scope).to_string()),
                e.content
                    .spans()
                    .iter()
                    .map(|(range, scope)| {
                        (
                            range.start.index(),
                            range.end.index(),
                            scope_name(ed, *scope).to_string(),
                        )
                    })
                    .collect(),
            )
        })
        .collect();
    v.sort_by_key(|(line, ..)| *line);
    v
}

/// `extra_highlights_for(SOURCE, bid)`, paired with the live buffer
/// substring each span covers. Lets a test assert "this span covers the
/// changed word" without predicting the word diff's exact tokenization.
fn highlights(
    ed: &Editor,
    bid: BufferId,
) -> Vec<(
    hume_rope::offset::CharOffset,
    hume_rope::offset::CharOffset,
    String,
    String,
)> {
    highlights_in(ed, bid, SOURCE)
}

fn highlights_in(
    ed: &Editor,
    bid: BufferId,
    source: &str,
) -> Vec<(
    hume_rope::offset::CharOffset,
    hume_rope::offset::CharOffset,
    String,
    String,
)> {
    let text = ed.state.buffers.get(bid).text();
    ed.state
        .config
        .decorations
        .extra_highlights_for(source, bid)
        .iter()
        .map(|e| {
            (
                e.start,
                e.end,
                scope_name(ed, e.scope).to_string(),
                text.slice(ExclusiveRange::new(e.start, e.end)).to_string(),
            )
        })
        .collect()
}

// ── Gutter signs ─────────────────────────────────────────────────────────────

#[test]
fn signs_pure_addition_marks_one_plus_per_line() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(tmp.path(), None);

    let repo = tempfile::tempdir().unwrap();
    git_init(repo.path());
    commit_file(repo.path(), "f.txt", "one\ntwo\nthree\n", "v1");
    std::fs::write(repo.path().join("f.txt"), "one\nALPHA\nBETA\ntwo\nthree\n").unwrap();
    let bid = open(&mut ed, &repo.path().join("f.txt"));

    drain_until(&mut ed, |ed| {
        !ed.state
            .config
            .decorations
            .signs_for(SOURCE, bid)
            .is_empty()
    });

    assert_eq!(
        signs(&ed, bid),
        vec![
            (1, "+".to_string(), "diff.plus".to_string()),
            (2, "+".to_string(), "diff.plus".to_string()),
        ],
        "a 20-line paste should show one + per line, not one per hunk"
    );
}

#[test]
fn signs_change_marks_tilde_per_line() {
    // `setup()`'s claim must be held before any `git` spawn below.
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(tmp.path(), None);

    let repo = tempfile::tempdir().unwrap();
    git_init(repo.path());
    commit_file(repo.path(), "f.txt", "a\nb\nc\n", "v1");
    std::fs::write(repo.path().join("f.txt"), "a\nCHANGED\nc\n").unwrap();
    let bid = open(&mut ed, &repo.path().join("f.txt"));

    drain_until(&mut ed, |ed| {
        !ed.state
            .config
            .decorations
            .signs_for(SOURCE, bid)
            .is_empty()
    });

    assert_eq!(
        signs(&ed, bid),
        vec![(1, "~".to_string(), "diff.delta".to_string())]
    );
}

#[test]
fn signs_pure_deletion_marks_line_above_gap() {
    // `setup()`'s claim must be held before any `git` spawn below.
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(tmp.path(), None);

    let repo = tempfile::tempdir().unwrap();
    git_init(repo.path());
    commit_file(repo.path(), "f.txt", "a\nb\nc\nd\ne\n", "v1");
    std::fs::write(repo.path().join("f.txt"), "a\nb\nd\ne\n").unwrap();
    let bid = open(&mut ed, &repo.path().join("f.txt"));

    drain_until(&mut ed, |ed| {
        !ed.state
            .config
            .decorations
            .signs_for(SOURCE, bid)
            .is_empty()
    });

    assert_eq!(
        signs(&ed, bid),
        vec![(1, "▁".to_string(), "diff.minus".to_string())],
        "deleting 'c' must mark line 1 ('b'), the line above the gap, with the \
         bottom-aligned boundary glyph"
    );
}

#[test]
fn signs_deletion_at_start_marks_line_zero_with_top_glyph() {
    // `setup()`'s claim must be held before any `git` spawn below.
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(tmp.path(), None);

    let repo = tempfile::tempdir().unwrap();
    git_init(repo.path());
    commit_file(repo.path(), "f.txt", "a\nb\nc\n", "v1");
    std::fs::write(repo.path().join("f.txt"), "b\nc\n").unwrap();
    let bid = open(&mut ed, &repo.path().join("f.txt"));

    drain_until(&mut ed, |ed| {
        !ed.state
            .config
            .decorations
            .signs_for(SOURCE, bid)
            .is_empty()
    });

    assert_eq!(
        signs(&ed, bid),
        vec![(0, "▔".to_string(), "diff.minus".to_string())],
        "deleting the first line has no line above to anchor on, so it marks line \
         0 with the top-aligned boundary glyph instead"
    );
}

#[test]
fn signs_deletion_at_end_of_file_marks_last_content_line() {
    // `setup()`'s claim must be held before any `git` spawn below.
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(tmp.path(), None);

    let repo = tempfile::tempdir().unwrap();
    git_init(repo.path());
    commit_file(repo.path(), "f.txt", "a\nb\nc\n", "v1");
    std::fs::write(repo.path().join("f.txt"), "a\nb\n").unwrap();
    let bid = open(&mut ed, &repo.path().join("f.txt"));

    drain_until(&mut ed, |ed| {
        !ed.state
            .config
            .decorations
            .signs_for(SOURCE, bid)
            .is_empty()
    });

    assert_eq!(
        signs(&ed, bid),
        vec![(1, "▁".to_string(), "diff.minus".to_string())],
        "deleting the last line ('c') must mark line 1 ('b') without an \
         out-of-range set-signs! call: new-start-line (2) equals the buffer's \
         content line count"
    );

    let errors = error_log(&ed);
    assert!(errors.is_empty(), "no out-of-range error; got {errors:?}");
}

// ── Inline rendering ────────────────────────────────────────────────────────

#[test]
fn inline_change_renders_virtual_line_word_spans_and_tint() {
    // `setup()`'s claim must be held before any `git` spawn below.
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(
        tmp.path(),
        Some(r#"(hashmap (make-default-comparator) 'inline #t)"#),
    );

    let repo = tempfile::tempdir().unwrap();
    git_init(repo.path());
    commit_file(repo.path(), "f.txt", "one\nfoo bar baz\nthree\n", "v1");
    std::fs::write(repo.path().join("f.txt"), "one\nfoo QUX baz\nthree\n").unwrap();
    let bid = open(&mut ed, &repo.path().join("f.txt"));

    drain_until(&mut ed, |ed| {
        !ed.state
            .config
            .decorations
            .virtual_lines_for(SOURCE, bid)
            .is_empty()
    });

    assert_eq!(
        vlines(&ed, bid),
        vec![(
            0,
            false,
            "foo bar baz".to_string(),
            Some("diff.minus.line".to_string()),
            vec![(4, 7, "diff.minus.word".to_string())],
        )],
        "the removed ref line anchors after line 0, carries the whole old \
         text, and underlines just the removed word ('bar')"
    );
    assert_eq!(
        highlights(&ed, bid),
        vec![(
            co(8),
            co(11),
            "diff.plus.word".to_string(),
            "QUX".to_string()
        )],
        "the new-side span must cover the live buffer's replacement word"
    );
    assert_eq!(line_bgs(&ed, bid), vec![(1, "diff.delta.line".to_string())]);
    assert_eq!(
        signs(&ed, bid),
        vec![(1, "~".to_string(), "diff.delta".to_string())]
    );
}

#[test]
fn inline_tab_indented_deletion_keeps_a_literal_tab_that_still_renders_at_the_right_display_column()
{
    // `setup()`'s claim must be held before any `git` spawn below.
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(
        tmp.path(),
        Some(r#"(hashmap (make-default-comparator) 'inline #t)"#),
    );
    ed.view.theme = crate::testing::build_snapshot_theme();

    let repo = tempfile::tempdir().unwrap();
    git_init(repo.path());
    commit_file(repo.path(), "f.txt", "one\n\ttabbed line\nthree\n", "v1");
    std::fs::write(repo.path().join("f.txt"), "one\nthree\n").unwrap();
    let bid = open(&mut ed, &repo.path().join("f.txt"));

    drain_until(&mut ed, |ed| {
        !ed.state
            .config
            .decorations
            .virtual_lines_for(SOURCE, bid)
            .is_empty()
    });

    assert_eq!(
        vlines(&ed, bid),
        vec![(
            0,
            false,
            "\ttabbed line".to_string(),
            Some("diff.minus.line".to_string()),
            Vec::new(),
        )],
        "set-virtual-lines! now accepts a literal tab in 'text and no longer \
         expands it; the engine expands it at render time instead, the \
         same as a real buffer line's tab"
    );
    assert_eq!(
        line_bgs(&ed, bid),
        Vec::<(usize, String)>::new(),
        "a pure deletion has no live new-side line to tint"
    );

    // Frame-level: the tab must still land on the default 4-wide stop on
    // screen, exactly as it did when the plugin expanded it by hand.
    let snap = render_to_styled_string(&mut ed, Rect::new(0, 0, 40, 8));
    insta::assert_snapshot!(snap);
}

#[test]
fn inline_wide_cjk_before_tab_in_a_deletion_shifts_the_tab_on_screen() {
    // The plugin stores a deleted line verbatim and the engine expands its
    // tabs, so a wide char correctly shifts the stop by its full 2-column
    // width. Counting one Scheme char per preceding character would land the
    // tab after a wide CJK grapheme one column early.
    // `setup()`'s claim must be held before any `git` spawn below.
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(
        tmp.path(),
        Some(r#"(hashmap (make-default-comparator) 'inline #t)"#),
    );
    ed.view.theme = crate::testing::build_snapshot_theme();

    let repo = tempfile::tempdir().unwrap();
    git_init(repo.path());
    commit_file(repo.path(), "f.txt", "one\n\u{6F22}\ttabbed\nthree\n", "v1");
    std::fs::write(repo.path().join("f.txt"), "one\nthree\n").unwrap();
    let bid = open(&mut ed, &repo.path().join("f.txt"));

    drain_until(&mut ed, |ed| {
        !ed.state
            .config
            .decorations
            .virtual_lines_for(SOURCE, bid)
            .is_empty()
    });

    assert_eq!(
        vlines(&ed, bid),
        vec![(
            0,
            false,
            "\u{6F22}\ttabbed".to_string(),
            Some("diff.minus.line".to_string()),
            Vec::new(),
        )],
        "the stored text is the line verbatim, no plugin-side expansion"
    );

    // 漢 occupies columns 0-1, so the tab (tab_width 4) advances from
    // column 2 to column 4, not column 3, which a char-counting (not
    // column-counting) expansion would have produced.
    let snap = render_to_styled_string(&mut ed, Rect::new(0, 0, 40, 8));
    insta::assert_snapshot!(snap);
}

#[test]
fn inline_pure_addition_has_no_virtual_line_only_tint() {
    // `setup()`'s claim must be held before any `git` spawn below.
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(
        tmp.path(),
        Some(r#"(hashmap (make-default-comparator) 'inline #t)"#),
    );

    let repo = tempfile::tempdir().unwrap();
    git_init(repo.path());
    commit_file(repo.path(), "f.txt", "one\nthree\n", "v1");
    std::fs::write(repo.path().join("f.txt"), "one\ntwo\nthree\n").unwrap();
    let bid = open(&mut ed, &repo.path().join("f.txt"));

    drain_until(&mut ed, |ed| {
        !ed.state
            .config
            .decorations
            .line_backgrounds_for(SOURCE, bid)
            .is_empty()
    });

    assert_eq!(
        vlines(&ed, bid),
        Vec::new(),
        "nothing was removed, so a pure addition contributes no virtual line"
    );
    assert_eq!(line_bgs(&ed, bid), vec![(1, "diff.plus.line".to_string())]);
}

/// A pure deletion of several lines renders every removed line as a ghost
/// line, in order.
#[test]
fn inline_pure_deletion_of_several_lines_renders_every_ghost_line() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(
        tmp.path(),
        Some(r#"(hashmap (make-default-comparator) 'inline #t)"#),
    );

    let repo = tempfile::tempdir().unwrap();
    git_init(repo.path());
    commit_file(
        repo.path(),
        "f.txt",
        "top\ndel1\ndel2\ndel3\ndel4\ndel5\nbottom\n",
        "v1",
    );
    std::fs::write(repo.path().join("f.txt"), "top\nbottom\n").unwrap();
    let bid = open(&mut ed, &repo.path().join("f.txt"));

    drain_until(&mut ed, |ed| {
        !ed.state
            .config
            .decorations
            .virtual_lines_for(SOURCE, bid)
            .is_empty()
    });

    let texts: Vec<String> = vlines(&ed, bid)
        .into_iter()
        .map(|(_, _, text, ..)| text)
        .collect();
    assert_eq!(texts, vec!["del1", "del2", "del3", "del4", "del5"]);
}

// ── Commands and shared state ────────────────────────────────────────────────

// ── render-diff: another plugin's hunks under its own source ────────────────

const OTHER_SOURCE: &str = "other-diff";

/// `:render-probe` renders `hunks` (a Scheme list literal) for the focused
/// buffer under `OTHER_SOURCE` through the public `git-diff/render-diff`
/// command, the way a plugin that is not `core:git-diff` calls it,
/// `:render-clear` renders no hunks under the same source, and
/// `:render-release` releases it through `git-diff/release-diff`.
fn render_probe_source(hunks: &str) -> String {
    format!(
        r#"(define-typed-command! "render-probe" ""
             (lambda (bid) (call! "git-diff/render-diff" bid "{OTHER_SOURCE}" {hunks})))
           (define-typed-command! "render-clear" ""
             (lambda (bid) (call! "git-diff/render-diff" bid "{OTHER_SOURCE}" (list))))
           (define-typed-command! "render-release" ""
             (lambda (bid) (call! "git-diff/release-diff" bid "{OTHER_SOURCE}")))"#
    )
}

/// A one-line change of "foo bar baz" to "foo QUX baz" at line 1 whose word
/// spans mark the first word, so the drawing can only have come from the spans.
const HUNK_WITH_WORDS: &str = r#"(list (hashmap (make-default-comparator) 'old-start-line 1 'old-end-line 2 'new-start-line 1 'new-end-line 2
    'old-lines (list "foo bar baz") 'new-lines (list "foo QUX baz")
    'words (hashmap (make-default-comparator) 'old (list (hashmap (make-default-comparator) 'line 1 'start-char-col 0 'end-char-col 3))
                 'new (list (hashmap (make-default-comparator) 'start-char 4 'end-char 7)))))"#;

/// Asserts what `render-probe` drew: the removed line with `old_span` underlined,
/// and `new_span` (a char range of the live buffer, with the text it covers)
/// highlighted.
fn render_probe_expectations(
    ed: &Editor,
    bid: BufferId,
    old_span: (usize, usize),
    new_span: (usize, usize, &str),
) {
    assert_eq!(
        vlines_in(ed, bid, OTHER_SOURCE),
        vec![(
            0,
            false,
            "foo bar baz".to_string(),
            Some("diff.minus.line".to_string()),
            vec![(old_span.0, old_span.1, "diff.minus.word".to_string())],
        )],
        "the removed line anchors after line 0 and underlines the old span"
    );
    assert_eq!(
        highlights_in(ed, bid, OTHER_SOURCE),
        vec![(
            co(new_span.0),
            co(new_span.1),
            "diff.plus.word".to_string(),
            new_span.2.to_string()
        )],
        "the new-side span covers its range of the live buffer"
    );
    assert_eq!(
        line_background_pairs(ed, OTHER_SOURCE, bid),
        vec![(1, "diff.delta.line".to_string())]
    );
    assert!(
        vlines(ed, bid).is_empty()
            && highlights(ed, bid).is_empty()
            && line_bgs(ed, bid).is_empty(),
        "another source's rendering must never touch core:git-diff's own"
    );
}

fn render_probe_buffer(hunks: &str) -> (Editor, RealRuntimeDirs, BufferId, tempfile::TempDir) {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, guard) = setup_with_source(tmp.path(), None, &render_probe_source(hunks));
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("f.txt"), "one\nfoo QUX baz\nthree\n").unwrap();
    let bid = open(&mut ed, &dir.path().join("f.txt"));
    type_cmd(&mut ed, ":render-probe");
    (ed, guard, bid, dir)
}

#[test]
fn render_diff_draws_word_spans_from_the_hunk_under_the_callers_source() {
    let (ed, _guard, bid, _dir) = render_probe_buffer(HUNK_WITH_WORDS);
    render_probe_expectations(&ed, bid, (0, 3), (4, 7, "foo"));
}

/// Two changed lines, with a span only on the second of each side: the old
/// span lands on the second virtual line, the new one at the second line's
/// own offset in the buffer.
#[test]
fn render_diff_places_each_span_on_the_line_it_names() {
    let hunk = r#"(list (hashmap (make-default-comparator) 'old-start-line 1 'old-end-line 3 'new-start-line 1 'new-end-line 3
        'old-lines (list "foo bar baz" "thr33") 'new-lines (list "foo QUX baz" "three")
        'words (hashmap (make-default-comparator) 'old (list (hashmap (make-default-comparator) 'line 2 'start-char-col 3 'end-char-col 5))
                     'new (list (hashmap (make-default-comparator) 'start-char 18 'end-char 20)))))"#;
    let (ed, _guard, bid, _dir) = render_probe_buffer(hunk);
    assert_eq!(
        vlines_in(&ed, bid, OTHER_SOURCE),
        vec![
            (
                0,
                false,
                "foo bar baz".to_string(),
                Some("diff.minus.line".to_string()),
                vec![],
            ),
            (
                0,
                false,
                "thr33".to_string(),
                Some("diff.minus.line".to_string()),
                vec![(3, 5, "diff.minus.word".to_string())],
            ),
        ]
    );
    assert_eq!(
        highlights_in(&ed, bid, OTHER_SOURCE),
        vec![(
            co(18),
            co(20),
            "diff.plus.word".to_string(),
            "re".to_string()
        )]
    );
}

#[test]
fn render_diff_with_no_hunks_clears_the_callers_source() {
    let (mut ed, _guard, bid, _dir) = render_probe_buffer(HUNK_WITH_WORDS);
    assert!(!vlines_in(&ed, bid, OTHER_SOURCE).is_empty(), "setup");
    type_cmd(&mut ed, ":render-clear");
    assert!(vlines_in(&ed, bid, OTHER_SOURCE).is_empty());
    assert!(highlights_in(&ed, bid, OTHER_SOURCE).is_empty());
    assert!(line_background_pairs(&ed, OTHER_SOURCE, bid).is_empty());
}

/// [`setup`] with `'inline` on, then the [`render_probe_source`] commands.
fn setup_inline_with_probes(tmp: &Path) -> (Editor, RealRuntimeDirs) {
    let (mut ed, guard) = setup(
        tmp,
        Some(r#"(hashmap (make-default-comparator) 'signs #t 'inline #t)"#),
    );
    let mut host = ed.scripting.take().expect("setup() installs a host");
    eval_with_real_host(
        &mut ed,
        &mut host,
        &render_probe_source(HUNK_WITH_WORDS),
        tmp,
    );
    ed.scripting = Some(host);
    (ed, guard)
}

/// Opens a dirty tracked file and waits for `core:git-diff`'s own inline diff.
fn open_dirty_buffer(ed: &mut Editor) -> (BufferId, tempfile::TempDir) {
    let repo = tempfile::tempdir().unwrap();
    git_init(repo.path());
    commit_file(repo.path(), "f.txt", "one\nfoo bar baz\nthree\n", "v1");
    std::fs::write(repo.path().join("f.txt"), "one\nfoo QUX baz\nthree\n").unwrap();
    let bid = open(ed, &repo.path().join("f.txt"));
    drain_until(ed, |ed| !vlines(ed, bid).is_empty());
    (bid, repo)
}

/// [`open_dirty_buffer`] for the default config, where only signs are on: waits
/// for the signs instead of the inline diff.
fn open_dirty_buffer_signs_only(ed: &mut Editor) -> (BufferId, tempfile::TempDir) {
    let repo = tempfile::tempdir().unwrap();
    git_init(repo.path());
    commit_file(repo.path(), "f.txt", "one\nfoo bar baz\nthree\n", "v1");
    std::fs::write(repo.path().join("f.txt"), "one\nfoo QUX baz\nthree\n").unwrap();
    let bid = open(ed, &repo.path().join("f.txt"));
    drain_until(ed, |ed| !signs(ed, bid).is_empty());
    (bid, repo)
}

fn own_inline_is_empty(ed: &Editor, bid: BufferId) -> bool {
    vlines(ed, bid).is_empty() && highlights(ed, bid).is_empty() && line_bgs(ed, bid).is_empty()
}

#[test]
fn another_sources_drawing_hides_the_own_inline_diff_until_released() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup_inline_with_probes(tmp.path());
    let (bid, _repo) = open_dirty_buffer(&mut ed);
    let own_vlines = vlines(&ed, bid);

    type_cmd(&mut ed, ":render-probe");
    assert!(
        own_inline_is_empty(&ed, bid),
        "the caller's drawing replaces the own inline diff"
    );
    assert!(!signs(&ed, bid).is_empty(), "signs stay");

    type_cmd(&mut ed, ":toggle-inline-diff");
    type_cmd(&mut ed, ":toggle-inline-diff");
    settle_until_idle(&mut ed);
    assert!(
        own_inline_is_empty(&ed, bid),
        "re-enabling and refreshing while hidden draws nothing"
    );

    type_cmd(&mut ed, ":render-release");
    assert_eq!(vlines(&ed, bid), own_vlines, "release draws it back");
    assert!(vlines_in(&ed, bid, OTHER_SOURCE).is_empty());
    assert!(highlights_in(&ed, bid, OTHER_SOURCE).is_empty());
    assert!(line_background_pairs(&ed, OTHER_SOURCE, bid).is_empty());
}

#[test]
fn drawing_no_hunks_keeps_the_own_inline_diff_hidden() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup_inline_with_probes(tmp.path());
    let (bid, _repo) = open_dirty_buffer(&mut ed);

    type_cmd(&mut ed, ":render-probe");
    type_cmd(&mut ed, ":render-clear");

    assert!(own_inline_is_empty(&ed, bid));
}

#[test]
fn render_diff_under_the_own_source_raises_and_draws_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let probe = format!(
        r#"(define-typed-command! "render-own" ""
             (lambda (bid) (call! "git-diff/render-diff" bid "{SOURCE}" {HUNK_WITH_WORDS})))"#
    );
    let (mut ed, _guard) = setup_with_source(tmp.path(), None, &probe);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("f.txt"), "one\nfoo QUX baz\nthree\n").unwrap();
    let bid = open(&mut ed, &dir.path().join("f.txt"));

    type_cmd(&mut ed, ":render-own");

    assert!(own_inline_is_empty(&ed, bid));
    assert!(
        ed.state
            .message_log
            .entries()
            .any(|e| e.severity == Severity::Error && e.text.contains("core:git-diff's own")),
        "log: {:?}",
        ed.state.message_log.entries().collect::<Vec<_>>()
    );
}

/// `:probe-*` typed commands reach the mappable `git-diff/*` commands through
/// `call!`, the way a key binding or an `init.scm` command does.
const TOGGLE_PROBES: &str = r#"
(define-typed-command! "probe-inline" ""
  (lambda (bid) (call! "git-diff/toggle-inline-diff" bid)))
(define-typed-command! "probe-signs" ""
  (lambda (bid) (call! "git-diff/toggle-git-signs" bid)))
(define-typed-command! "probe-show" ""
  (lambda (bid) (call! "git-diff/show-inline-diff" bid "HEAD~1")))
(define-typed-command! "probe-show-bad" ""
  (lambda (bid) (call! "git-diff/show-inline-diff" bid 7)))
(define-typed-command! "probe-state" ""
  (lambda (bid)
    (log! 'info (if (call! "git-diff/inline-diff?" bid) "inline=on" "inline=off"))))
"#;

/// Two commits, working tree equal to HEAD, buffer open and settled.
fn open_clean_two_commit_buffer(ed: &mut Editor) -> (BufferId, tempfile::TempDir) {
    let repo = tempfile::tempdir().unwrap();
    git_init(repo.path());
    commit_file(repo.path(), "f.txt", "one\ntwo\nthree\n", "v1");
    commit_file(repo.path(), "f.txt", "one\nCHANGED\nthree\n", "v2");
    let bid = open(ed, &repo.path().join("f.txt"));
    settle_until_idle(ed);
    (bid, repo)
}

#[test]
fn mappable_inline_toggle_flips_the_rendering_and_the_query_follows() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup_with_source(tmp.path(), None, TOGGLE_PROBES);
    let (bid, _repo) = open_dirty_buffer_signs_only(&mut ed);

    type_cmd(&mut ed, ":probe-state");
    assert_eq!(ed.state.status_msg.text(), Some("inline=off"));

    type_cmd(&mut ed, ":probe-inline");
    drain_until(&mut ed, |ed| !vlines(ed, bid).is_empty());
    type_cmd(&mut ed, ":probe-state");
    assert_eq!(ed.state.status_msg.text(), Some("inline=on"));

    type_cmd(&mut ed, ":probe-inline");
    assert!(own_inline_is_empty(&ed, bid));
    type_cmd(&mut ed, ":probe-state");
    assert_eq!(ed.state.status_msg.text(), Some("inline=off"));
}

#[test]
fn mappable_signs_toggle_flips_the_gutter_signs() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup_with_source(tmp.path(), None, TOGGLE_PROBES);
    let (bid, _repo) = open_dirty_buffer_signs_only(&mut ed);
    assert!(!signs(&ed, bid).is_empty(), "sanity: signs default on");

    type_cmd(&mut ed, ":probe-signs");
    assert!(signs(&ed, bid).is_empty());

    type_cmd(&mut ed, ":probe-signs");
    drain_until(&mut ed, |ed| !signs(ed, bid).is_empty());
}

#[test]
fn show_inline_diff_turns_inline_on_against_the_given_ref() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup_with_source(tmp.path(), None, TOGGLE_PROBES);
    let (bid, _repo) = open_clean_two_commit_buffer(&mut ed);
    assert!(vlines(&ed, bid).is_empty(), "sanity: tree equals HEAD");

    type_cmd(&mut ed, ":probe-show");
    drain_until(&mut ed, |ed| !vlines(ed, bid).is_empty());
    assert_eq!(vlines(&ed, bid)[0].2, "two", "diffs against HEAD~1 (v1)");

    type_cmd(&mut ed, ":probe-show");
    settle_until_idle(&mut ed);
    assert!(
        !vlines(&ed, bid).is_empty(),
        "a second show keeps inline on instead of toggling it off"
    );
}

#[test]
fn show_inline_diff_with_a_non_string_ref_raises() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup_with_source(tmp.path(), None, TOGGLE_PROBES);
    let (bid, _repo) = open_clean_two_commit_buffer(&mut ed);

    type_cmd(&mut ed, ":probe-show-bad");

    assert!(vlines(&ed, bid).is_empty());
    assert!(
        ed.state.message_log.entries().any(|e| {
            e.severity == Severity::Error
                && e.text.contains("git-diff/show-inline-diff")
                && e.text.contains("ref must be a string")
        }),
        "log: {:?}",
        ed.state.message_log.entries().collect::<Vec<_>>()
    );
}

#[test]
fn bare_toggle_off_clears_only_that_rendering() {
    // `setup()`'s claim must be held before any `git` spawn below.
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(
        tmp.path(),
        Some(r#"(hashmap (make-default-comparator) 'signs #t 'inline #t)"#),
    );

    let repo = tempfile::tempdir().unwrap();
    git_init(repo.path());
    commit_file(repo.path(), "f.txt", "one\nfoo\nthree\n", "v1");
    std::fs::write(repo.path().join("f.txt"), "one\nbar\nthree\n").unwrap();
    let bid = open(&mut ed, &repo.path().join("f.txt"));

    drain_until(&mut ed, |ed| {
        !ed.state
            .config
            .decorations
            .signs_for(SOURCE, bid)
            .is_empty()
    });
    assert!(!signs(&ed, bid).is_empty(), "sanity: signs on");
    assert!(!line_bgs(&ed, bid).is_empty(), "sanity: inline on");

    type_cmd(&mut ed, ":toggle-git-signs");
    ed.settle();

    assert!(
        signs(&ed, bid).is_empty(),
        "a bare toggle off must clear the toggled rendering"
    );
    assert!(
        !line_bgs(&ed, bid).is_empty(),
        "the other, still-enabled rendering must be untouched"
    );
}

#[test]
fn explicit_ref_toggle_sets_ref_and_re_renders_the_other_enabled_rendering() {
    // `setup()`'s claim must be held before any `git` spawn below.
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(
        tmp.path(),
        Some(r#"(hashmap (make-default-comparator) 'signs #t 'inline #f)"#),
    );

    let repo = tempfile::tempdir().unwrap();
    git_init(repo.path());
    commit_file(repo.path(), "f.txt", "one\ntwo\nthree\n", "v1");
    commit_file(repo.path(), "f.txt", "one\nCHANGED\nthree\n", "v2");
    // Working tree now matches HEAD (v2) exactly: the default-ref diff is
    // empty, isolating the effect of the explicit-ref toggle below.
    let bid = open(&mut ed, &repo.path().join("f.txt"));

    // Let the buffer-open-triggered default-ref (HEAD) refresh finish first.
    // Otherwise its debounced fetch, captured with the pre-toggle ref,
    // can complete after the explicit-ref toggle below and overwrite its
    // freshly fetched HEAD~1 blob with HEAD's (empty-diff) one.
    settle_until_idle(&mut ed);

    // Turn inline on, explicitly pointed at the older commit.
    type_cmd(&mut ed, ":toggle-inline-diff HEAD~1");
    drain_until(&mut ed, |ed| {
        !ed.state
            .config
            .decorations
            .virtual_lines_for(SOURCE, bid)
            .is_empty()
    });

    assert_eq!(
        vlines(&ed, bid)
            .into_iter()
            .map(|(line, before, text, ..)| (line, before, text))
            .collect::<Vec<_>>(),
        vec![(0, false, "two".to_string())],
        "must diff against HEAD~1 ('two'), not the config default HEAD"
    );
    assert_eq!(line_bgs(&ed, bid), vec![(1, "diff.delta.line".to_string())]);
    assert_eq!(
        signs(&ed, bid),
        vec![(1, "~".to_string(), "diff.delta".to_string())],
        "signs stayed enabled the whole time; setting the ref from the \
         inline command must re-render it too, not just inline"
    );

    // Sticky across a bare off/on cycle: still HEAD~1, not back to HEAD.
    type_cmd(&mut ed, ":toggle-inline-diff");
    ed.settle();
    assert!(vlines(&ed, bid).is_empty(), "sanity: bare toggle off");

    type_cmd(&mut ed, ":toggle-inline-diff");
    drain_until(&mut ed, |ed| {
        !ed.state
            .config
            .decorations
            .virtual_lines_for(SOURCE, bid)
            .is_empty()
    });
    assert_eq!(
        vlines(&ed, bid)
            .into_iter()
            .map(|(line, before, text, ..)| (line, before, text))
            .collect::<Vec<_>>(),
        vec![(0, false, "two".to_string())],
        "a bare re-toggle must keep the last explicit ref (HEAD~1), not \
         reset to the config default. HEAD would show no diff at all here"
    );
}

// ── Ref completion ────────────────────────────────────────────────────────────

/// Tab on `:toggle-git-signs`'/`:toggle-inline-diff`'s shared ref argument
/// completes against the focused buffer's own repo: branches and tags
/// alike, fetched async (`git for-each-ref`), same shape as the branch-
/// tracking statusline element (branch.scm).
#[test]
fn toggle_git_signs_tab_completes_a_ref() {
    // `setup()`'s claim must be held before any `git` spawn below.
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(tmp.path(), None);

    let (repo, path) = commit_and_checkout("f.txt", "one\ntwo\nthree\n", "feature-x");
    git(repo.path(), &["tag", "v1.2.3"]);
    open(&mut ed, &path);
    settle_until_idle(&mut ed);

    ed.handle_key(key(':'));
    type_chars(&mut ed, "toggle-git-signs v1.2");
    ed.handle_key(key_tab());
    drain_until(&mut ed, |ed| minibuf_input(ed) == "toggle-git-signs v1.2.3");
}

/// The `:toggle-inline-diff` twin: same source, named by
/// `#:complete` on both commands.
#[test]
fn toggle_inline_diff_tab_completes_a_ref() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(tmp.path(), None);

    let (repo, path) = commit_and_checkout("f.txt", "one\ntwo\nthree\n", "feature-x");
    git(repo.path(), &["tag", "v1.2.3"]);
    open(&mut ed, &path);
    settle_until_idle(&mut ed);

    ed.handle_key(key(':'));
    type_chars(&mut ed, "toggle-inline-diff v1.2");
    ed.handle_key(key_tab());
    drain_until(&mut ed, |ed| {
        minibuf_input(ed) == "toggle-inline-diff v1.2.3"
    });
}

/// No path (an unsaved scratch buffer) answers empty rather than spawning
/// `git` at all or erroring. Tab is simply a no-op.
#[test]
fn ref_completion_with_no_buffer_path_is_a_silent_no_op() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(tmp.path(), None);

    ed.handle_key(key(':'));
    type_chars(&mut ed, "toggle-git-signs HEAD");
    ed.handle_key(key_tab());
    ed.settle();
    assert_eq!(minibuf_input(&ed), "toggle-git-signs HEAD");
}

// ── Lifecycle and failure ────────────────────────────────────────────────────

#[test]
fn untracked_file_shows_no_diff_and_logs_nothing() {
    // `setup()`'s claim must be held before any `git` spawn below.
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(tmp.path(), None);

    let repo = tempfile::tempdir().unwrap();
    git_init(repo.path());
    commit_file(repo.path(), "README", "readme\n", "init");
    std::fs::write(repo.path().join("new.txt"), "hello\nworld\n").unwrap();
    let bid = open(&mut ed, &repo.path().join("new.txt"));
    // Opening any file itself reports an Info status ("Opened new.txt"),
    // which also lands in status_msg. Capture it so the assertion below
    // isolates the plugin's own (silent) behavior from that unrelated message.
    let status_after_open = ed.state.status_msg.clone();

    // No positive signal exists for "the fetch ran and found nothing":
    // wait for the debounce and the `git cat-file` job it starts to finish.
    settle_until_idle(&mut ed);

    assert!(
        signs(&ed, bid).is_empty(),
        "an untracked file must show no diff"
    );
    assert_eq!(
        ed.state.status_msg, status_after_open,
        "an untracked file's failed fetch is the silent 'trace branch; it \
         must not overwrite the status line with a warning/error of its own"
    );
    assert_eq!(
        ed.state.config.decorations.sign_source_count(bid),
        0,
        "a buffer git-diff never renders a sign for must never reserve a \
         gutter slot for it: the whole point of per-buffer registration"
    );
}

/// Two buffers in the same session: one tracked-and-dirty (registers its
/// sign source the moment it has a hunk to show), one entirely outside a
/// repo (never registers at all). Registration must be scoped to the buffer
/// that actually needed it: the untracked buffer's gutter must stay
/// slot-free regardless of what the tracked buffer did.
#[test]
fn sign_source_registration_is_scoped_to_the_buffer_that_needs_it() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(tmp.path(), None);

    let tracked_repo = tempfile::tempdir().unwrap();
    git_init(tracked_repo.path());
    commit_file(tracked_repo.path(), "f.txt", "one\ntwo\n", "v1");
    std::fs::write(tracked_repo.path().join("f.txt"), "one\nALPHA\ntwo\n").unwrap();
    let tracked_bid = open(&mut ed, &tracked_repo.path().join("f.txt"));

    let untracked_dir = tempfile::tempdir().unwrap();
    std::fs::write(untracked_dir.path().join("plain.txt"), "hello\n").unwrap();
    let untracked_bid = open(&mut ed, &untracked_dir.path().join("plain.txt"));

    drain_until(&mut ed, |ed| {
        !ed.state
            .config
            .decorations
            .signs_for(SOURCE, tracked_bid)
            .is_empty()
    });

    assert_eq!(
        ed.state.config.decorations.sign_source_count(tracked_bid),
        1,
        "the tracked, dirty buffer reserves its one sign slot"
    );
    assert_eq!(
        ed.state.config.decorations.sign_source_count(untracked_bid),
        0,
        "an unrelated buffer outside any repo must never reserve a slot, \
         even though git-diff has registered for another buffer this session"
    );
}

#[test]
fn explicit_bad_ref_logs_warning_status_message() {
    // `setup()`'s claim must be held before any `git` spawn below.
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(tmp.path(), None);

    let repo = tempfile::tempdir().unwrap();
    git_init(repo.path());
    commit_file(repo.path(), "f.txt", "one\ntwo\nthree\n", "v1");
    let bid = open(&mut ed, &repo.path().join("f.txt"));

    type_cmd(&mut ed, ":toggle-git-signs not-a-real-ref-xyz");
    drain_until(&mut ed, |ed| ed.state.status_msg.text().is_some());

    let msg = ed.state.status_msg.text().unwrap().to_owned();
    assert!(
        msg.contains("git-diff"),
        "a bad ref given explicitly must surface a status message; got {msg:?}"
    );
    assert!(
        signs(&ed, bid).is_empty(),
        "a failed explicit-ref fetch must not leave stale signs painted"
    );
}

#[test]
fn a_bad_explicit_ref_warns_only_for_the_command_that_gave_it() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(tmp.path(), None);
    let repo = tempfile::tempdir().unwrap();
    git_init(repo.path());
    commit_file(repo.path(), "f.txt", "one\n", "v1");
    commit_file(repo.path(), "o.txt", "o\n", "v2");
    let path = repo.path().join("f.txt");
    open(&mut ed, &path);
    let fetch_failures = |ed: &Editor| -> Vec<Severity> {
        ed.state
            .message_log
            .entries()
            .filter(|e| e.text.contains("`git cat-file` failed"))
            .map(|e| e.severity)
            .collect()
    };

    settle_until_idle(&mut ed);

    type_cmd(&mut ed, ":toggle-git-signs not-a-real-ref-xyz");
    drain_until(&mut ed, |ed| !fetch_failures(ed).is_empty());
    assert_eq!(fetch_failures(&ed), vec![Severity::Warning]);

    open(&mut ed, &repo.path().join("o.txt"));
    ed.settle();
    open(&mut ed, &path);
    drain_until(&mut ed, |ed| fetch_failures(ed).len() == 2);
    assert_eq!(
        fetch_failures(&ed),
        vec![Severity::Warning, Severity::Trace],
        "the refetch a buffer enter starts is not an answer to a command"
    );
}

#[test]
fn saving_keeps_the_cached_blob_until_the_editor_regains_focus() {
    // `setup()`'s claim must be held before any `git` spawn below.
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(
        tmp.path(),
        Some(r#"(hashmap (make-default-comparator) 'inline #t)"#),
    );

    let repo = tempfile::tempdir().unwrap();
    git_init(repo.path());
    commit_file(repo.path(), "f.txt", "one\ntwo\nthree\n", "v1");
    commit_file(repo.path(), "f.txt", "one\nCHANGED\nthree\n", "v2");
    // Dirty the working tree back to v1: buffer opens differing from HEAD (v2).
    std::fs::write(repo.path().join("f.txt"), "one\ntwo\nthree\n").unwrap();
    let bid = open(&mut ed, &repo.path().join("f.txt"));

    drain_until(&mut ed, |ed| {
        !ed.state
            .config
            .decorations
            .virtual_lines_for(SOURCE, bid)
            .is_empty()
    });
    assert_eq!(
        vlines(&ed, bid)[0].2,
        "CHANGED",
        "sanity: initial fetch cached HEAD (v2)'s blob"
    );

    // HEAD moves while the buffer stays open (an external commit). The
    // plugin has no way to know, so its cached ref-text blob goes stale.
    commit_file(repo.path(), "f.txt", "one\nFINAL\nthree\n", "v3");

    // Insert then undo, a small, in-place edit (unlike a full `:e!`
    // reload, which replaces the whole buffer and would disturb every
    // decoration's remapped anchor regardless of the plugin's own logic),
    // fires on-text-changed with the buffer's content unchanged, isolating
    // its effect from on-buffer-save's.
    ed.feed_key(key('i'));
    ed.feed_key(key('!'));
    ed.feed_key(key_esc());
    ed.feed_key(key('u'));
    settle_until_idle(&mut ed);
    assert_eq!(
        vlines(&ed, bid)[0].2,
        "CHANGED",
        "on-text-changed alone must not invalidate the cached ref blob, \
         still diffing against the stale v2 cache, not the real v3 HEAD"
    );

    // Forced: the external v3 commit above changed f.txt's on-disk mtime
    // under this buffer, and a plain `:w` would otherwise refuse with
    // "file has changed on disk", a real, separate protection this test
    // isn't exercising.
    ed.execute_typed("w!", None).unwrap();
    settle_until_idle(&mut ed);
    assert_eq!(
        vlines(&ed, bid)[0].2,
        "CHANGED",
        "a save to the same path leaves the ref blob as fetched"
    );

    // The refetch needs a real subprocess round trip: `drain_until`, not a
    // fixed sleep+settle, since the timer firing and the process completing
    // are two separate async stages that don't land in the same settle().
    ed.handle_input(termina::event::Event::FocusIn);
    drain_until(&mut ed, |ed| {
        vlines(ed, bid).first().map(|v| v.2.as_str()) == Some("FINAL")
    });
}

#[test]
fn regaining_focus_picks_up_a_commit_made_outside_the_editor() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(tmp.path(), None);
    let repo = dirty_six_line_repo();
    let bid = open(&mut ed, &repo.path().join("f.txt"));
    drain_until(&mut ed, |ed| !signs(ed, bid).is_empty());

    git(repo.path(), &["commit", "-q", "-a", "-m", "v2"]);
    ed.handle_input(termina::event::Event::FocusIn);
    drain_until(&mut ed, |ed| signs(ed, bid).is_empty());
}

#[test]
fn saving_to_a_new_path_diffs_against_that_path() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(tmp.path(), None);
    let repo = dirty_six_line_repo();
    commit_file(repo.path(), "g.txt", "a\nb\nC\nd\nE\nf\n", "g");
    std::fs::remove_file(repo.path().join("g.txt")).unwrap();
    let bid = open(&mut ed, &repo.path().join("f.txt"));
    drain_until(&mut ed, |ed| !signs(ed, bid).is_empty());

    let g = repo.path().join("g.txt");
    ed.execute_typed("w", Some(g.to_str().unwrap())).unwrap();
    let delta = |line| vec![(line, "~".to_string(), "diff.delta".to_string())];
    drain_until(&mut ed, |ed| signs(ed, bid) == delta(2));
}

#[test]
fn buffer_close_after_open_leaves_no_stray_error() {
    // `setup()`'s claim must be held before any `git` spawn below.
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(tmp.path(), None);

    let repo = tempfile::tempdir().unwrap();
    git_init(repo.path());
    commit_file(repo.path(), "f.txt", "one\ntwo\nthree\n", "v1");
    std::fs::write(repo.path().join("f.txt"), "one\nCHANGED\nthree\n").unwrap();
    open(&mut ed, &repo.path().join("f.txt"));

    // Close once on-buffer-open's debounce has fired and its background
    // `git cat-file` is in flight. on-buffer-close's remove-buffer!
    // must leave no callback able to misfire against this now-closed buffer.
    settle_until_fetch_in_flight(&mut ed);
    ed.execute_typed("bd", None).unwrap();
    settle_until_idle(&mut ed);

    let errors = error_log(&ed);
    assert!(
        errors.is_empty(),
        "a stray post-close callback must not error; got {errors:?}"
    );
}

// ── Branch tracking ──────────────────────────────────────────────────────────

#[test]
fn git_branch_element_shows_current_branch_for_the_focused_buffer() {
    // `setup_with_git_branch()`'s claim must be held before any `git` spawn below.
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup_with_git_branch(tmp.path());

    let (_repo, path) = commit_and_checkout("f.txt", "one\ntwo\nthree\n", "feature-x");
    open(&mut ed, &path);

    drain_until(&mut ed, |ed| custom_text(ed, "git-branch") == "(feature-x)");
}

#[test]
fn git_branch_element_uses_the_icon_style_when_configured() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup_with_git_branch_config(
        tmp.path(),
        Some("(hashmap (make-default-comparator) 'branch-style 'icon)"),
    );

    let (_repo, path) = commit_and_checkout("f.txt", "one\ntwo\nthree\n", "feature-x");
    open(&mut ed, &path);

    drain_until(&mut ed, |ed| custom_text(ed, "git-branch") == "⎇ feature-x");
}

#[test]
fn bad_branch_style_fails_plugin_load_with_prefixed_error() {
    let guard = RealRuntimeDirs::new();
    assert_core_plugin_load_fails(
        guard.dirs(),
        &format!(
            "(load-plugin! \"core:stdlib\")\n{}",
            eager_load_source(
                "core:git-diff",
                Some("(hashmap (make-default-comparator) 'branch-style 'bogus)")
            )
        ),
        "git-diff",
        &["branch-style", "must be one of 'parens, 'icon"],
    );
}

#[test]
fn git_branch_element_is_empty_outside_a_repo() {
    // `setup_with_git_branch()`'s claim must be held before any `git` spawn below.
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup_with_git_branch(tmp.path());

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("f.txt"), "one\ntwo\nthree\n").unwrap();
    open(&mut ed, &dir.path().join("f.txt"));

    settle_until_idle(&mut ed);
    assert_eq!(custom_text(&ed, "git-branch"), "");
}

#[test]
fn git_branch_element_switches_with_the_focused_buffer() {
    // `setup_with_git_branch()`'s claim must be held before any `git` spawn below.
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup_with_git_branch(tmp.path());

    let (_repo_a, path_a) = commit_and_checkout("a.txt", "one\n", "alpha");
    let (_repo_b, path_b) = commit_and_checkout("b.txt", "one\n", "beta");

    open(&mut ed, &path_a);
    drain_until(&mut ed, |ed| custom_text(ed, "git-branch") == "(alpha)");

    open(&mut ed, &path_b);
    drain_until(&mut ed, |ed| custom_text(ed, "git-branch") == "(beta)");

    // `:e` on an already-open path re-focuses it rather than duplicating.
    // Proves on-buffer-enter re-fetches on every focus change, not just
    // the first.
    open(&mut ed, &path_a);
    drain_until(&mut ed, |ed| custom_text(ed, "git-branch") == "(alpha)");
}

#[test]
fn git_branch_element_refreshes_on_save() {
    // `setup_with_git_branch()`'s claim must be held before any `git` spawn below.
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup_with_git_branch(tmp.path());

    let (repo, path) = commit_and_checkout("f.txt", "one\ntwo\nthree\n", "orig");
    open(&mut ed, &path);
    drain_until(&mut ed, |ed| custom_text(ed, "git-branch") == "(orig)");

    // HEAD moves without any focus change; the plugin has no way to know
    // until the next hook fire. Same commit, so the working tree (and the
    // file's on-disk mtime) is untouched: a plain `:w` isn't blocked by
    // the "file changed on disk" guard.
    git(repo.path(), &["checkout", "-q", "-b", "moved"]);
    ed.execute_typed("w", None).unwrap();

    // The `drain_until` alone proves `on-buffer-save` re-checks the branch,
    // not just `on-buffer-enter`: it cannot have gone stale-"orig" and then
    // happened to match "moved" by coincidence.
    drain_until(&mut ed, |ed| custom_text(ed, "git-branch") == "(moved)");
}

#[test]
fn closing_the_buffer_during_a_branch_fetch_leaves_no_stray_error() {
    // `setup_with_git_branch()`'s claim must be held before any `git` spawn below.
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup_with_git_branch(tmp.path());

    let (_repo, path) = commit_and_checkout("f.txt", "one\ntwo\nthree\n", "feature-x");
    open(&mut ed, &path);

    // Close once on-buffer-enter's debounced refresh-branch! has fired and
    // its background `git rev-parse` callback is pending.
    // `buffer-path`/`set-statusline-text!` both hard-error on a stale bid,
    // so neither may fire against this now-closed one without first
    // checking `git-diff/buffer-entry`, which `remove-buffer!` clears
    // synchronously below, before either callback can run.
    settle_until_fetch_in_flight(&mut ed);
    ed.execute_typed("bd", None).unwrap();
    settle_until_idle(&mut ed);

    let errors = error_log(&ed);
    assert!(
        errors.is_empty(),
        "a stray post-close branch callback must not error; got {errors:?}"
    );
}

#[test]
fn git_branch_element_never_fetches_while_unplaced() {
    // Plain `setup()`: `"custom:git-branch"` is never placed here.
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(tmp.path(), None);

    let (_repo, path) = commit_and_checkout("f.txt", "one\ntwo\nthree\n", "feature-x");
    let bid = open(&mut ed, &path);
    settle_until_idle(&mut ed);

    // No entry at all for `bid`, not merely an empty string, which would
    // also be produced by a fetch that ran and failed. Distinguishes "no
    // fetch ran" from "a fetch ran and found nothing".
    assert!(
        !ed.state.config.statusline_text.contains_key(&bid),
        "an unplaced element must not spawn `git rev-parse` at all: {:?}",
        ed.state.config.statusline_text
    );
}

#[test]
fn git_branch_element_activates_when_placed_after_open() {
    // Plain `setup()`: the buffer opens and settles before the element is
    // ever placed, so the initial `on-buffer-enter` fetch must have been
    // skipped (see the sibling `_never_fetches_while_unplaced` test).
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(tmp.path(), None);

    let (_repo, path) = commit_and_checkout("f.txt", "one\ntwo\nthree\n", "feature-x");
    open(&mut ed, &path);
    settle_until_idle(&mut ed);

    let mut host = ed.scripting.take().expect("setup() installs a host");
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(set-option! "statusline" (hashmap (make-default-comparator) 'left '("custom:git-branch") 'center '() 'right '()))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);

    drain_until(&mut ed, |ed| custom_text(ed, "git-branch") == "(feature-x)");
}

// ── Config ────────────────────────────────────────────────────────────────────

#[test]
fn config_flips_default_signs_and_inline() {
    // `setup()`'s claim must be held before any `git` spawn below.
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(
        tmp.path(),
        Some(r#"(hashmap (make-default-comparator) 'signs #f 'inline #t)"#),
    );

    let repo = tempfile::tempdir().unwrap();
    git_init(repo.path());
    commit_file(repo.path(), "f.txt", "one\ntwo\nthree\n", "v1");
    std::fs::write(repo.path().join("f.txt"), "one\nCHANGED\nthree\n").unwrap();
    let bid = open(&mut ed, &repo.path().join("f.txt"));

    drain_until(&mut ed, |ed| {
        !ed.state
            .config
            .decorations
            .line_backgrounds_for(SOURCE, bid)
            .is_empty()
    });

    assert!(
        signs(&ed, bid).is_empty(),
        "signs must start off when #:config sets 'signs #f"
    );
    assert_eq!(
        line_bgs(&ed, bid),
        vec![(1, "diff.delta.line".to_string())],
        "inline must start on when #:config sets 'inline #t"
    );
}

#[test]
fn bad_config_value_fails_plugin_load_with_prefixed_error() {
    let guard = RealRuntimeDirs::new();
    assert_core_plugin_load_fails(
        guard.dirs(),
        &format!(
            "(load-plugin! \"core:stdlib\")\n{}",
            eager_load_source(
                "core:git-diff",
                Some("(hashmap (make-default-comparator) 'signs \"yes\")")
            )
        ),
        "git-diff",
        &["must be #t or #f"],
    );
}

/// Loading `core:git-diff` without `core:stdlib` must fail to load
/// (contained, not aborting `eval_init`): its first config read's `call!`
/// raises, naming the stdlib command.
#[test]
fn missing_stdlib_errors_at_load() {
    let guard = RealRuntimeDirs::new();
    // No `(load-plugin! "core:stdlib")`: the test covers its absence.
    assert_core_plugin_load_fails(
        guard.dirs(),
        r#"(load-plugin! "core:git-diff") (activate-after-init! "core:git-diff" #f)"#,
        "git-diff",
        &["unknown command: stdlib/config-boolean"],
    );
}

// ── Painted state, ref freshness, git invocation ────────────────────────────

/// Deletes the buffer's lines from line 2 on, leaving `a\nb\n`.
fn delete_from_third_line(ed: &mut Editor) {
    ed.feed_key(key('j'));
    ed.feed_key(key('j'));
    ed.feed_key(key('x'));
    for _ in 0..3 {
        ed.feed_key(key_ctrl('x'));
    }
    ed.feed_key(key('d'));
    ed.settle();
}

/// Six-line fixture: HEAD holds `a..f`, the working tree changes `e`.
fn dirty_six_line_repo() -> tempfile::TempDir {
    let repo = tempfile::tempdir().unwrap();
    git_init(repo.path());
    commit_file(repo.path(), "f.txt", "a\nb\nc\nd\ne\nf\n", "v1");
    std::fs::write(repo.path().join("f.txt"), "a\nb\nc\nd\nE\nf\n").unwrap();
    repo
}

#[test]
fn editing_a_buffer_with_no_file_arms_no_refresh_timer() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(tmp.path(), None);
    settle_until_idle(&mut ed);
    assert!(ed.doc().path().is_none(), "sanity: a scratch buffer");

    type_text(&mut ed, "x");
    ed.settle();
    assert!(
        ed.timers.is_empty(),
        "a buffer with no file has nothing to diff against"
    );
}

#[test]
fn a_buffer_opened_before_the_plugin_loads_diffs_with_the_config_defaults() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup_lazy_on_typed_commands(tmp.path());
    let repo = dirty_six_line_repo();
    commit_file(repo.path(), "o.txt", "o\n", "v2");
    let path = repo.path().join("f.txt");
    let bid = open(&mut ed, &path);
    ed.settle();

    open(&mut ed, &repo.path().join("o.txt"));
    type_cmd(&mut ed, ":toggle-inline-diff");
    ed.settle();
    open(&mut ed, &path);
    drain_until(&mut ed, |ed| !signs(ed, bid).is_empty());
    assert_eq!(
        signs(&ed, bid),
        vec![(4, "~".to_string(), "diff.delta".to_string())]
    );
    assert!(vlines(&ed, bid).is_empty(), "'inline defaults to off");
}

#[test]
fn the_first_inline_toggle_on_an_untracked_buffer_keeps_the_signs_default() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup_lazy_on_typed_commands(tmp.path());
    let repo = dirty_six_line_repo();
    let bid = open(&mut ed, &repo.path().join("f.txt"));
    ed.settle();

    type_cmd(&mut ed, ":toggle-inline-diff");
    drain_until(&mut ed, |ed| !vlines(ed, bid).is_empty());
    assert_eq!(
        signs(&ed, bid),
        vec![(4, "~".to_string(), "diff.delta".to_string())],
        "'signs defaults to on"
    );
}

#[test]
fn the_first_signs_toggle_on_an_untracked_buffer_turns_signs_on() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup_lazy_on_typed_commands(tmp.path());
    let repo = dirty_six_line_repo();
    let bid = open(&mut ed, &repo.path().join("f.txt"));
    ed.settle();

    type_cmd(&mut ed, ":toggle-git-signs");
    drain_until(&mut ed, |ed| !signs(ed, bid).is_empty());
    assert_eq!(
        ed.state.status_msg.text(),
        Some("git-diff: signs on (HEAD)")
    );
}

#[test]
fn toggling_signs_on_after_both_renderings_were_off_paints_the_current_diff() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(
        tmp.path(),
        Some(r#"(hashmap (make-default-comparator) 'signs #f 'inline #f)"#),
    );
    let repo = dirty_six_line_repo();
    let bid = open(&mut ed, &repo.path().join("f.txt"));
    ed.settle();

    type_cmd(&mut ed, ":toggle-git-signs");
    drain_until(&mut ed, |ed| !signs(ed, bid).is_empty());
    type_cmd(&mut ed, ":toggle-git-signs");
    ed.settle();
    assert!(signs(&ed, bid).is_empty(), "sanity: signs off");

    delete_from_third_line(&mut ed);
    type_cmd(&mut ed, ":toggle-git-signs");
    assert_eq!(
        ed.state.status_msg.text(),
        Some("git-diff: signs on (HEAD)"),
        "the toggle must complete instead of painting hunks for lines that are gone"
    );
    drain_until(&mut ed, |ed| !signs(ed, bid).is_empty());

    assert_eq!(
        signs(&ed, bid),
        vec![(1, "▁".to_string(), "diff.minus".to_string())],
        "c..f were deleted, so the only mark is the deletion boundary under line b"
    );
}

#[test]
fn drawing_another_sources_hunks_while_signs_wait_for_a_fetch_paints_no_old_signs() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup_with_source(
        tmp.path(),
        Some(r#"(hashmap (make-default-comparator) 'signs #f 'inline #f)"#),
        &render_probe_source("(list)"),
    );
    let repo = dirty_six_line_repo();
    let bid = open(&mut ed, &repo.path().join("f.txt"));
    ed.settle();

    type_cmd(&mut ed, ":toggle-git-signs");
    drain_until(&mut ed, |ed| !signs(ed, bid).is_empty());
    type_cmd(&mut ed, ":toggle-git-signs");
    ed.settle();
    delete_from_third_line(&mut ed);

    type_cmd(&mut ed, ":toggle-git-signs HEAD");
    type_cmd(&mut ed, ":render-probe");
    assert_eq!(
        ed.state.status_msg.text(),
        None,
        "the draw must succeed instead of painting hunks for lines that are gone"
    );
    assert!(
        signs(&ed, bid).is_empty(),
        "the fetch has not landed, so no signs may be painted from the earlier text's hunks"
    );

    drain_until(&mut ed, |ed| !signs(ed, bid).is_empty());
    assert_eq!(
        signs(&ed, bid),
        vec![(1, "▁".to_string(), "diff.minus".to_string())]
    );
}

#[test]
fn toggling_signs_off_on_a_buffer_that_never_showed_signs_reserves_no_gutter_slot() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(tmp.path(), None);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("plain.txt"), "hello\n").unwrap();
    let bid = open(&mut ed, &dir.path().join("plain.txt"));
    settle_until_idle(&mut ed);

    type_cmd(&mut ed, ":toggle-git-signs");
    ed.settle();

    assert_eq!(ed.state.config.decorations.sign_source_count(bid), 0);
}

#[test]
fn releasing_a_source_right_after_an_edit_draws_the_inline_diff_of_the_current_text() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup_with_source(
        tmp.path(),
        Some(r#"(hashmap (make-default-comparator) 'signs #f 'inline #t)"#),
        &render_probe_source("(list)"),
    );
    let repo = dirty_six_line_repo();
    let bid = open(&mut ed, &repo.path().join("f.txt"));
    drain_until(&mut ed, |ed| !line_bgs(ed, bid).is_empty());

    type_cmd(&mut ed, ":render-probe");
    delete_from_third_line(&mut ed);
    type_cmd(&mut ed, ":render-release");
    ed.settle();

    let removed: Vec<_> = vlines(&ed, bid).into_iter().map(|v| v.2).collect();
    assert_eq!(removed, vec!["c", "d", "e", "f"]);
}

#[test]
fn switching_back_to_a_buffer_picks_up_a_commit_made_outside_the_editor() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(tmp.path(), None);
    let repo = dirty_six_line_repo();
    let path = repo.path().join("f.txt");
    let bid = open(&mut ed, &path);
    drain_until(&mut ed, |ed| !signs(ed, bid).is_empty());

    git(repo.path(), &["commit", "-q", "-a", "-m", "v2"]);
    let other = tempfile::tempdir().unwrap();
    std::fs::write(other.path().join("o.txt"), "o\n").unwrap();
    open(&mut ed, &other.path().join("o.txt"));
    ed.settle();
    open(&mut ed, &path);
    drain_until(&mut ed, |ed| signs(ed, bid).is_empty());
}

#[test]
fn a_file_stored_through_a_git_filter_diffs_as_its_checked_out_text() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(tmp.path(), None);
    let repo = tempfile::tempdir().unwrap();
    git_init(repo.path());
    commit_file(repo.path(), ".gitattributes", "f.txt ident\n", "attrs");
    commit_file(repo.path(), "f.txt", "$Id$\nx\n", "v1");
    std::fs::remove_file(repo.path().join("f.txt")).unwrap();
    git(repo.path(), &["checkout", "-q", "--", "f.txt"]);
    let checked_out = std::fs::read_to_string(repo.path().join("f.txt")).unwrap();
    std::fs::write(repo.path().join("f.txt"), checked_out.replace("x\n", "y\n")).unwrap();
    let bid = open(&mut ed, &repo.path().join("f.txt"));
    drain_until(&mut ed, |ed| !signs(ed, bid).is_empty());

    assert_eq!(
        signs(&ed, bid),
        vec![(1, "~".to_string(), "diff.delta".to_string())],
        "only the edited line differs; the expanded `$Id$` line matches the filtered blob"
    );
}

#[test]
fn a_ref_that_looks_like_a_git_option_is_not_run_as_one() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(tmp.path(), None);
    let repo = tempfile::tempdir().unwrap();
    git_init(repo.path());
    commit_file(repo.path(), "f.txt", "a\n", "v1");
    std::fs::create_dir(repo.path().join("out:.")).unwrap();
    open(&mut ed, &repo.path().join("f.txt"));

    type_cmd(&mut ed, ":toggle-git-signs --output=out");
    settle_until_idle(&mut ed);

    assert!(
        !repo.path().join("out:./f.txt").exists(),
        "git must not have taken the ref as its --output option"
    );
}

/// Places the `custom:git-branch` statusline element.
const BRANCH_PLACED: &str = r#"(set-option! "statusline" (hashmap (make-default-comparator) 'left '("custom:git-branch") 'center '() 'right '()))"#;

/// Init source loading `core:git-diff`, with `config`, declared for Rust
/// buffers only.
fn rust_only_git_diff(config: Option<&str>) -> String {
    format!(
        "(define-language! \"rust\" '(\"rs\") '() '())\n\
         (declare-plugin! \"core:git-diff\" #:languages '(\"rust\"))\n{}",
        eager_load_source("core:git-diff", config)
    )
}

/// Whether `bid` shows a branch name in the `custom:git-branch` element.
fn has_branch(ed: &Editor, bid: BufferId) -> bool {
    ed.state
        .config
        .statusline_text
        .get(&bid)
        .and_then(|texts| texts.get("git-branch"))
        .is_some_and(|text| !text.is_empty())
}

/// A buffer leaving the languages `core:git-diff` is declared for keeps
/// none of its marks: the plugin clears its signs, inline diff and branch
/// text and gives back its sign slot, as the buffer's close would.
#[test]
fn a_buffer_leaving_git_diffs_languages_loses_its_marks() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup_with_init(
        tmp.path(),
        &format!(
            "{}\n{BRANCH_PLACED}",
            rust_only_git_diff(Some(
                "(hashmap (make-default-comparator) 'signs #t 'inline #t)"
            ))
        ),
    );
    let (_repo, path) = commit_and_checkout("f.rs", "one\ntwo\nthree\n", "topic");
    std::fs::write(&path, "one\nALPHA\ntwo\nTHREE\n").unwrap();
    let bid = open(&mut ed, &path);
    drain_until(&mut ed, |ed| {
        !signs(ed, bid).is_empty() && !line_bgs(ed, bid).is_empty() && has_branch(ed, bid)
    });
    assert!(
        !vlines(&ed, bid).is_empty(),
        "sanity: the inline diff is drawn"
    );

    let markdown = ed.state.config.languages.intern("markdown");
    ed.set_buffer_language(bid, Some(markdown)).expect_open();
    ed.settle();

    assert!(signs(&ed, bid).is_empty());
    assert!(line_bgs(&ed, bid).is_empty());
    assert!(vlines(&ed, bid).is_empty());
    assert!(highlights(&ed, bid).is_empty());
    assert!(!has_branch(&ed, bid));
    assert_eq!(ed.state.config.decorations.sign_source_count(bid), 0);
}

/// A focused buffer outside the languages `core:git-diff` is declared for
/// gets no branch name when the statusline changes.
#[test]
fn a_statusline_change_skips_a_focused_buffer_outside_git_diffs_languages() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup_with_init(tmp.path(), &rust_only_git_diff(None));
    let (_repo, notes) = commit_and_checkout("notes.md", "a\n", "topic");
    let main = notes.with_file_name("main.rs");
    std::fs::write(&main, "fn main() {}\n").unwrap();
    let notes_bid = open(&mut ed, &notes);
    ed.settle();
    let mut host = ed.scripting.take().expect("setup installs a host");
    eval_with_real_host(&mut ed, &mut host, BRANCH_PLACED, tmp.path());
    ed.scripting = Some(host);
    ed.settle();

    // A Rust buffer's branch fetch, scheduled after any for the notes,
    // marks when that one would have landed.
    let main_bid = open(&mut ed, &main);
    drain_until(&mut ed, |ed| has_branch(ed, main_bid));
    assert!(!has_branch(&ed, notes_bid));
}

/// Regaining focus neither tracks a pane's buffer outside the languages
/// `core:git-diff` is declared for nor fetches the branch of a focused one.
#[test]
fn focus_gained_skips_buffers_outside_git_diffs_languages() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup_with_init(
        tmp.path(),
        &format!("{}\n{BRANCH_PLACED}", rust_only_git_diff(None)),
    );
    let (_repo, notes) = commit_and_checkout("notes.md", "a\n", "topic");
    let main = notes.with_file_name("main.rs");
    std::fs::write(&main, "fn main() {}\n").unwrap();
    let notes_bid = open(&mut ed, &notes);
    ed.settle();
    ed.state
        .queue_event(crate::editor::event::EditorEvent::OnFocusGained);
    ed.settle();

    // A Rust buffer's branch fetch, scheduled after any for the notes,
    // marks when that one would have landed.
    let main_bid = open(&mut ed, &main);
    drain_until(&mut ed, |ed| has_branch(ed, main_bid));
    assert!(!has_branch(&ed, notes_bid));
}

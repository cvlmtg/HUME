// core:colorizer: end-to-end plugin tests.
//
// Loads the real plugin from the repo's `runtime/` tree onto a full editor,
// opens files as startup would, and asserts the extra-highlight spans the
// plugin sets and the styles their scopes resolve to in the live theme.
// Expected offsets are counted by hand from each fixture text.

use super::*;

use hume_engine::types::{ResolvedStyle, Scope};
use hume_grid::{Position, Rect, Rgb};
use hume_scripting::host::{CommandDispatch, NativeCall};
use test_fixtures::require_grammars;

const SOURCE: &str = "colorizer";

const STYLES_MARKER: &str = "colorizer-test: set-scope-styles!";
const SPANS_MARKER: &str = "colorizer-test: set-extra-highlights!";
const SEARCH_MARKER: &str = "colorizer-test: buffer-search";
const ENTRIES_MARKER: &str = "colorizer-test: palette entries";

/// Evaluated before the plugin loads: makes the plugin's environment as its
/// load would, and in it keeps the editor's two setters the plugin calls,
/// `buffer-search` and `string-matches` under other names and defines each
/// anew to log its marker at trace level and call the kept one, so a test
/// counts the calls in the message log. `string-matches` logs only for a text
/// with a newline: the palette table has one and a scanned line has none.
const COUNTING_CALLS: &str = r#"
(import (only (hume %editor) %new-environment %keep-environment!))
(let* ((made (%new-environment))
       (environment (car made)))
  (eval (cdr made) environment)
  (%keep-environment! "core:colorizer" environment)
  (for-each
    (lambda (form) (eval form environment))
    '((define colorizer-test/set-scope-styles! set-scope-styles!)
      (define colorizer-test/set-extra-highlights! set-extra-highlights!)
      (define colorizer-test/buffer-search buffer-search)
      (define colorizer-test/string-matches string-matches)
      (define (set-scope-styles! styles)
        (log! 'trace "colorizer-test: set-scope-styles!")
        (colorizer-test/set-scope-styles! styles))
      (define (set-extra-highlights! pane source spans)
        (log! 'trace "colorizer-test: set-extra-highlights!")
        (colorizer-test/set-extra-highlights! pane source spans))
      (define (buffer-search buffer re)
        (log! 'trace "colorizer-test: buffer-search")
        (colorizer-test/buffer-search buffer re))
      (define (string-matches text re)
        (when (string-contains text "\n")
          (log! 'trace "colorizer-test: palette entries"))
        (colorizer-test/string-matches text re)))))
"#;

const WHITE: Rgb = Rgb(0xff, 0xff, 0xff);
const BLACK: Rgb = Rgb(0, 0, 0);

/// An editor with the plugin loaded, `css`, `rust` and `toml` named by their
/// file extensions, and the clock held so each debounce runs out only when a test
/// says.
struct Colorizer {
    ed: Editor,
    tmp: tempfile::TempDir,
    _dirs: RealRuntimeDirs,
}

/// `config` is the source of the plugin's `#:config`.
fn colorizer_with(config: Option<&str>) -> Colorizer {
    let dirs = RealRuntimeDirs::new();
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = Editor::open(
        None,
        crate::editor::run::HEADLESS_TERMINAL,
        no_op_wake(),
        dirs.dirs(),
        test_cwd(),
    )
    .unwrap();
    for (language, extension) in [("css", "css"), ("rust", "rs"), ("toml", "toml")] {
        ed.state
            .config
            .languages
            .register_identity(language, &[extension], &[], &[])
            .unwrap();
    }
    let load = eager_load_source("core:colorizer", config);
    let mut host = new_host(&ed);
    eval_with_real_host(
        &mut ed,
        &mut host,
        &format!("{COUNTING_CALLS}\n(load-plugin! \"core:stdlib\")\n{load}"),
        tmp.path(),
    );
    ed.scripting = Some(host);
    crate::editor::settings::ops::apply_pending_theme(&mut ed.state, &mut ed.view);
    ed.state.clock.hold();
    Colorizer {
        ed,
        tmp,
        _dirs: dirs,
    }
}

fn colorizer() -> Colorizer {
    colorizer_with(None)
}

impl Colorizer {
    /// Opens `text` as `<tmp>/<name>` in the focused pane.
    fn open(&mut self, name: &str, text: &str) -> BufferId {
        open_in(&mut self.ed, self.tmp.path(), name, text)
    }

    /// Draws a frame, which arms the viewport hook's debounce, then lets it
    /// run out. No hook may have raised on the way.
    fn render(&mut self) {
        draw(&mut self.ed);
        self.ed.state.clock.advance(Duration::from_millis(200));
        self.ed.settle();
        assert_eq!(error_log(&self.ed), Vec::<String>::new());
    }

    /// Moves the held clock past the plugin's 50 ms edit debounce and
    /// settles.
    fn wait(&mut self) {
        self.ed.state.clock.advance(Duration::from_millis(60));
        self.ed.settle();
    }

    /// Presses `keys` one at a time, settling after each, with the clock
    /// held.
    fn press(&mut self, keys: impl IntoIterator<Item = CanonicalKey>) {
        for k in keys {
            self.ed.feed_key(k);
            self.ed.settle();
        }
    }

    /// `(start, end, scope)` of each span the plugin stored for `bid`,
    /// sorted.
    fn spans(&self, bid: BufferId) -> Vec<(usize, usize, String)> {
        extra_highlight_triples(&self.ed, SOURCE, bid)
    }

    /// How many times the plugin made the call `marker` names.
    fn calls(&self, marker: &str) -> usize {
        self.ed
            .state
            .message_log
            .entries()
            .filter(|e| e.text == marker)
            .count()
    }

    fn style(&self, scope: &'static str) -> ResolvedStyle {
        self.ed.view.theme.resolve_by_name(Scope(scope))
    }
}

/// Draws a frame at the headless terminal's size.
fn draw(ed: &mut Editor) {
    let Rect { width, height, .. } = crate::editor::run::HEADLESS_TERMINAL;
    frame(ed, width, height);
}

fn span(start: usize, end: usize, scope: &str) -> (usize, usize, String) {
    (start, end, scope.to_owned())
}

fn keys_for(text: &str) -> Vec<CanonicalKey> {
    text.chars().map(key).collect()
}

#[test]
fn hex_forms_paint_without_alpha() {
    let mut c = colorizer();
    let bid = c.open("a.rs", "#fff #ffff #123456 #12345678\n");
    c.render();

    assert_eq!(
        c.spans(bid),
        [
            span(0, 4, "colorizer.bg.ffffff"),
            span(5, 10, "colorizer.bg.ffffff"),
            span(11, 18, "colorizer.bg.123456"),
            span(19, 28, "colorizer.bg.123456"),
        ]
    );
    assert_eq!(c.style("colorizer.bg.ffffff").bg, Some(WHITE));
    assert_eq!(
        c.style("colorizer.bg.123456").bg,
        Some(Rgb(0x12, 0x34, 0x56))
    );
}

/// One literal per line: the line starts are 0, 7, 16, 22, 29, 41, 46, 52,
/// 57, 62, 70, 76 and 83.
const BOUNDARIES: &str = "&#123;\n#abcdefg\nx#fff\n(#fff)\ncolor:#fff;\n#123\n#1234\n#fff\n#12a\n\
                          #123456\n\u{e9}#fff\n\u{ab}#fff\u{bb}\n#fff\u{e9}\n";

#[test]
fn hex_boundaries() {
    let mut c = colorizer();
    let rust = c.open("a.rs", BOUNDARIES);
    c.render();
    let css = c.open("b.css", BOUNDARIES);
    c.render();

    let white = "colorizer.bg.ffffff";
    let always = [
        span(23, 27, white),
        span(35, 39, white),
        span(52, 56, white),
        span(57, 61, "colorizer.bg.1122aa"),
        span(62, 69, "colorizer.bg.123456"),
        span(71, 75, white),
        span(77, 81, white),
        span(83, 87, white),
    ];
    assert_eq!(c.spans(rust), always);
    let mut in_css = always.to_vec();
    in_css.extend([
        span(41, 45, "colorizer.bg.112233"),
        span(46, 51, "colorizer.bg.112233"),
    ]);
    in_css.sort();
    assert_eq!(c.spans(css), in_css);
}

/// The start of each line: 0, 12, 16, 28, 37, 49 and 62.
const NAMES: &str =
    "color: red;\nRED\n.red-button\n.btn-red\ntransparent\ncurrentcolor\n\u{e9}red\n";

#[test]
fn names_in_css_only() {
    let mut c = colorizer();
    let css = c.open("a.css", NAMES);
    c.render();
    let rust = c.open("b.rs", NAMES);
    c.render();

    let red = "colorizer.bg.ff0000";
    assert_eq!(
        c.spans(css),
        [span(7, 10, red), span(12, 15, red), span(63, 66, red)]
    );
    assert_eq!(c.spans(rust), []);
    assert_eq!(c.style(red).bg, Some(Rgb(0xff, 0, 0)));
}

#[test]
fn background_mode_contrast_and_foreground_mode() {
    let mut c = colorizer();
    c.open("a.rs", "#ffff00 #000080\n");
    c.render();
    let yellow = c.style("colorizer.bg.ffff00");
    assert_eq!(
        (yellow.bg, yellow.fg),
        (Some(Rgb(0xff, 0xff, 0)), Some(BLACK))
    );
    let navy = c.style("colorizer.bg.000080");
    assert_eq!((navy.bg, navy.fg), (Some(Rgb(0, 0, 0x80)), Some(WHITE)));

    let mut c = colorizer_with(Some(
        "(hashmap (make-default-comparator) 'mode 'foreground)",
    ));
    let bid = c.open("a.rs", "#ffff00\n");
    c.render();
    assert_eq!(c.spans(bid), [span(0, 7, "colorizer.fg.ffff00")]);
    let yellow = c.style("colorizer.fg.ffff00");
    assert_eq!((yellow.fg, yellow.bg), (Some(Rgb(0xff, 0xff, 0)), None));
}

#[test]
fn one_scope_per_color_and_no_restyle_without_new_colors() {
    let mut c = colorizer();
    let bid = c.open("a.rs", "#ff0000 #0000ff #ff0000\n");
    c.render();
    let (red, blue) = ("colorizer.bg.ff0000", "colorizer.bg.0000ff");
    assert_eq!(
        c.spans(bid),
        [span(0, 7, red), span(8, 15, blue), span(16, 23, red)]
    );
    assert_eq!(c.calls(STYLES_MARKER), 1, "two new colors, one call");

    let renders = c.calls(SPANS_MARKER);
    c.press([key('i'), key(' '), key_esc()]);
    c.wait();
    assert_eq!(c.calls(SPANS_MARKER), renders + 1, "the edit renders");
    assert_eq!(
        c.spans(bid),
        [span(1, 8, red), span(9, 16, blue), span(17, 24, red)]
    );
    assert_eq!(c.calls(STYLES_MARKER), 1);

    c.press([key('i')]);
    c.press(keys_for("#00ff00 #ffff00 "));
    c.press([key_esc()]);
    c.wait();
    assert_eq!(
        c.spans(bid)[..2],
        [
            span(0, 7, "colorizer.bg.00ff00"),
            span(8, 15, "colorizer.bg.ffff00")
        ]
    );
    assert_eq!(c.calls(STYLES_MARKER), 2, "two new colors, one call");
    assert_eq!(c.style("colorizer.bg.00ff00").bg, Some(Rgb(0, 0xff, 0)));
    assert_eq!(c.style("colorizer.bg.ffff00").bg, Some(Rgb(0xff, 0xff, 0)));
}

#[test]
fn two_panes_show_both_ranges() {
    let mut c = colorizer();
    let bid = c.open("a.rs", &"#ff0000\n".repeat(200));
    let first = c.ed.view.focused_pane();
    let second = vsplit_focused(&mut c.ed);
    seek_to_line(&mut c.ed, 150);
    c.render();

    let visible = |pid: PaneId| {
        let range = c.ed.last_shown_lines[&pid].1.visible;
        range.start.index()..range.end.index()
    };
    let (top, bottom) = (visible(first), visible(second));
    assert!(
        top.end < bottom.start && bottom.end < 200,
        "premise: {top:?} and {bottom:?} leave lines between and after them"
    );
    let expected: Vec<_> = top
        .chain(bottom)
        .map(|line| span(8 * line, 8 * line + 7, "colorizer.bg.ff0000"))
        .collect();
    assert_eq!(c.spans(bid), expected);
}

#[test]
fn overlapping_panes_paint_each_line_once() {
    let mut c = colorizer();
    let bid = c.open("a.rs", &"#ff0000\n".repeat(200));
    let first = c.ed.view.focused_pane();
    let second = vsplit_focused(&mut c.ed);
    seek_to_line(&mut c.ed, 30);
    c.render();

    let visible = |pid: PaneId| {
        let range = c.ed.last_shown_lines[&pid].1.visible;
        range.start.index()..range.end.index()
    };
    let (top, bottom) = (visible(first), visible(second));
    assert!(
        top.start < bottom.start && bottom.start < top.end && top.end < bottom.end,
        "premise: {top:?} and {bottom:?} overlap"
    );
    let expected: Vec<_> = (top.start..bottom.end)
        .map(|line| span(8 * line, 8 * line + 7, "colorizer.bg.ff0000"))
        .collect();
    assert_eq!(c.spans(bid), expected);
}

/// Lines of `#ff0000`, 7 chars each, and a budget of 70: the first 10
/// lines the focused pane shows claim it all, though another pane on the
/// buffer shows lines above them.
const TEN_LINES: &str = "(hashmap (make-default-comparator) 'max-render-chars 70)";

/// The spans of the 10 lines from `start`, at 8 chars a line.
fn ten_lines_from(start: usize) -> Vec<(usize, usize, String)> {
    (start..start + 10)
        .map(|line| span(8 * line, 8 * line + 7, "colorizer.bg.ff0000"))
        .collect()
}

#[test]
fn the_focused_pane_claims_the_budget_first() {
    let mut c = colorizer_with(Some(TEN_LINES));
    let bid = c.open("a.rs", &"#ff0000\n".repeat(200));
    let first = c.ed.view.focused_pane();
    let second = vsplit_focused(&mut c.ed);
    seek_to_line(&mut c.ed, 150);
    c.render();

    let visible = |pid: PaneId| {
        let range = c.ed.last_shown_lines[&pid].1.visible;
        range.start.index()..range.end.index()
    };
    let (top, focused) = (visible(first), visible(second));
    assert!(
        top.end < focused.start && focused.len() > 10,
        "premise: {top:?} is above {focused:?}, which shows more than 10 lines"
    );
    assert_eq!(c.spans(bid), ten_lines_from(focused.start));
}

#[test]
fn a_pane_in_another_tab_claims_after_the_shown_one() {
    let mut c = colorizer_with(Some(TEN_LINES));
    let bid = c.open("a.rs", &"#ff0000\n".repeat(200));
    let hidden = c.ed.view.focused_pane();
    let ed = &mut c.ed;
    let pane = focused_pane(ed);
    let ran = live_host!(ed)
        .run_command_sync("tab-new", pane, NativeCall::default())
        .expect("tab-new on the focused pane");
    assert!(ran, "premise: tab-new ran");
    seek_to_line(&mut c.ed, 150);
    c.render();

    let shown = c.ed.view.focused_pane();
    assert_ne!(shown, hidden, "premise: the new tab has its own pane");
    let range = c.ed.last_shown_lines[&shown].1.visible;
    let range = range.start.index()..range.end.index();
    assert!(
        range.start > 0 && range.len() > 10,
        "premise: {range:?} is below the hidden tab's top and shows more than 10 lines"
    );
    assert_eq!(c.spans(bid), ten_lines_from(range.start));
}

#[test]
fn a_render_of_the_painted_text_and_view_sets_nothing() {
    let mut c = colorizer();
    let bid = c.open("a.rs", "#ff0000\n");
    let first = c.ed.view.focused_pane();
    let second = vsplit_focused(&mut c.ed);
    c.render();
    let renders = c.calls(SPANS_MARKER);

    for pid in [first, second] {
        c.ed.queue_viewport_change(pid);
    }
    c.ed.settle();
    assert_eq!(c.calls(SPANS_MARKER), renders, "the same text and view");

    c.press([key('i'), key(' '), key_esc()]);
    c.wait();
    for pid in [first, second] {
        c.ed.queue_viewport_change(pid);
    }
    c.ed.settle();
    assert_eq!(c.calls(SPANS_MARKER), renders + 1, "one render of the edit");
    assert_eq!(c.spans(bid), [span(1, 8, "colorizer.bg.ff0000")]);
}

/// Lines of `#ff0000 #00ff00`, 16 chars with the newline. The view moves
/// down 5 lines, onto lines the first render painted and 5 below them, then
/// up past the first view's top by 5: each render paints the lines it shows.
#[test]
fn a_scroll_paints_the_lines_it_shows() {
    let mut c = colorizer();
    let bid = c.open("a.rs", &"#ff0000 #00ff00\n".repeat(200));
    let pid = c.ed.view.focused_pane();
    let painted = |lines: std::ops::Range<usize>| -> Vec<_> {
        lines
            .flat_map(|line| {
                [
                    span(16 * line, 16 * line + 7, "colorizer.bg.ff0000"),
                    span(16 * line + 8, 16 * line + 15, "colorizer.bg.00ff00"),
                ]
            })
            .collect()
    };

    for (cursor, shown) in [(60, 40..64), (65, 45..69), (38, 35..59)] {
        seek_to_line(&mut c.ed, cursor);
        c.render();
        let range = c.ed.last_shown_lines[&pid].1.visible;
        assert_eq!(
            range.start.index()..range.end.index(),
            shown,
            "premise: the view after line {cursor}"
        );
        assert_eq!(c.spans(bid), painted(shown));
    }
}

#[test]
fn edits_repaint_after_the_debounce() {
    let mut c = colorizer();
    let bid = c.open("a.rs", "a\n");
    c.render();
    assert_eq!(c.spans(bid), []);

    c.press([key('i')]);
    c.press(keys_for("#ff0000 "));
    c.press([key_esc()]);
    assert_eq!(c.spans(bid), [], "nothing paints before the debounce");
    c.wait();
    assert_eq!(c.spans(bid), [span(0, 7, "colorizer.bg.ff0000")]);

    c.press([key('u')]);
    c.wait();
    assert_eq!(c.spans(bid), []);

    let renders = c.calls(SPANS_MARKER);
    c.press([key('i')]);
    c.press(keys_for("bcdef"));
    c.press([key_esc()]);
    c.wait();
    assert_eq!(c.calls(SPANS_MARKER), renders + 1);
}

#[test]
fn toggle_clears_and_restores() {
    let mut c = colorizer();
    let bid = c.open("a.rs", "#ff0000\n");
    c.render();
    let painted = [span(0, 7, "colorizer.bg.ff0000")];
    assert_eq!(c.spans(bid), painted);

    c.ed.execute_typed("toggle-colorizer", None).unwrap();
    c.ed.settle();
    assert_eq!(c.spans(bid), []);
    c.ed.execute_typed("toggle-colorizer", None).unwrap();
    c.ed.settle();
    assert_eq!(c.spans(bid), painted);

    run(
        &mut c.ed,
        c.tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane) (call! "colorizer/toggle" pane)))"#,
    );
    c.ed.execute_typed("go", None).unwrap();
    c.ed.settle();
    assert_eq!(c.spans(bid), []);
    assert_eq!(error_log(&c.ed), Vec::<String>::new());
}

/// Once the session holds as many scope names as it lets in, a color the
/// plugin has painted before still paints and a new one does not, with one
/// warning for the session.
#[test]
fn at_the_scope_name_limit_only_painted_colors_paint() {
    let mut c = colorizer();
    let bid = c.open("a.rs", "#ff0000\n");
    c.render();
    c.ed.view.registry.fill_to_limit();
    let warnings = |c: &Colorizer| {
        c.ed.state
            .message_log
            .entries()
            .filter(|e| e.text.contains("as many scope names as it allows"))
            .count()
    };

    let red = "colorizer.bg.ff0000";
    for (typed, expected) in [
        ("#ff0000 #00ff00 ", vec![span(0, 7, red), span(16, 23, red)]),
        (
            "#0000ff #ff0000 ",
            vec![span(8, 15, red), span(16, 23, red), span(32, 39, red)],
        ),
    ] {
        c.press([key('i')]);
        c.press(keys_for(typed));
        c.press([key_esc()]);
        c.wait();
        assert_eq!(c.spans(bid), expected);
        assert_eq!(error_log(&c.ed), Vec::<String>::new());
        assert_eq!(warnings(&c), 1);
    }
}

#[test]
fn painting_can_start_off() {
    let mut c = colorizer_with(Some("(hashmap (make-default-comparator) 'enabled #f)"));
    let bid = c.open("a.rs", "#ff0000\n");
    c.render();
    assert_eq!(c.spans(bid), []);

    c.ed.execute_typed("toggle-colorizer", None).unwrap();
    c.ed.settle();
    assert_eq!(c.spans(bid), [span(0, 7, "colorizer.bg.ff0000")]);
}

#[test]
fn named_languages_come_from_the_config() {
    let mut c = colorizer_with(Some(
        "(hashmap (make-default-comparator) 'named-languages '(\"rust\"))",
    ));
    let rust = c.open("a.rs", "red\n");
    c.render();
    let css = c.open("b.css", "red\n");
    c.render();

    assert_eq!(c.spans(rust), [span(0, 3, "colorizer.bg.ff0000")]);
    assert_eq!(c.spans(css), []);
}

#[test]
fn a_language_change_renders_at_once() {
    let mut c = colorizer();
    let bid = c.open("a.txt", "red\n");
    c.render();
    assert_eq!(
        c.spans(bid),
        [],
        "premise: a buffer with no language paints no names"
    );

    run_set(&mut c.ed, "buffer language=css").unwrap();
    c.ed.settle();

    assert_eq!(c.spans(bid), [span(0, 3, "colorizer.bg.ff0000")]);
}

#[test]
fn a_long_line_is_skipped() {
    let mut c = colorizer_with(Some(
        "(hashmap (make-default-comparator) 'max-render-chars 20)",
    ));
    let long = format!("x #00ff00 {}", "x".repeat(20));
    assert_eq!(long.chars().count(), 30, "premise: the first line is long");
    let bid = c.open("a.rs", &format!("{long}\n#ff0000\n"));
    c.render();

    assert_eq!(c.spans(bid), [span(31, 38, "colorizer.bg.ff0000")]);
}

/// A budget of 20: the first line claims 7, the second needs 16 of the 13
/// left and is skipped, the third claims 7 of them.
#[test]
fn the_render_budget_skips_and_continues() {
    let mut c = colorizer_with(Some(
        "(hashmap (make-default-comparator) 'max-render-chars 20)",
    ));
    let skipped = "x #0000ff xxxxxx";
    assert_eq!(
        skipped.chars().count(),
        16,
        "premise: the second line needs 16"
    );
    let bid = c.open("a.rs", &format!("#ff0000\n{skipped}\n#00ff00\n"));
    c.render();

    assert_eq!(
        c.spans(bid),
        [
            span(0, 7, "colorizer.bg.ff0000"),
            span(25, 32, "colorizer.bg.00ff00")
        ]
    );
}

/// The default budget is 8,000 chars: a first line of 8,000 claims all of
/// it, and the 7 chars of the second line, shown below it with wrapping
/// off, do not fit what is left.
#[test]
fn the_default_budget_is_8000_chars() {
    let mut c = colorizer();
    let first = format!("#ff0000 {}", "x".repeat(8_000 - 8));
    assert_eq!(first.chars().count(), 8_000, "premise: the first line");
    let bid = c.open("a.rs", &format!("{first}\n#00ff00\n"));
    run_set(&mut c.ed, "global wrap-mode=none").expect(":set global wrap-mode=none");
    c.render();
    let pid = c.ed.view.focused_pane();
    let shown = c.ed.last_shown_lines[&pid].1.visible;
    assert_eq!(
        shown.start.index()..shown.end.index(),
        0..2,
        "premise: both lines are shown"
    );

    assert_eq!(c.spans(bid), [span(0, 7, "colorizer.bg.ff0000")]);
}

#[test]
fn styles_survive_a_theme_switch() {
    let mut c = colorizer();
    c.open("a.rs", "#ff0000\n");
    c.render();
    let red = c.style("colorizer.bg.ff0000");
    assert_eq!((red.bg, red.fg), (Some(Rgb(0xff, 0, 0)), Some(BLACK)));

    type_cmd(&mut c.ed, ":theme dracula");
    c.ed.settle();

    assert_eq!(c.ed.state.shown_theme, "dracula");
    assert_eq!(c.style("colorizer.bg.ff0000"), red);
}

#[test]
fn a_render_after_close_does_nothing() {
    let mut c = colorizer();
    let bid = c.open("a.rs", "#ff0000\n");
    c.render();
    assert!(!c.spans(bid).is_empty(), "premise: the buffer paints");

    c.press([key('i'), key('x'), key_esc()]);
    c.ed.execute_typed("bd!", None).unwrap();
    c.wait();

    assert_eq!(error_log(&c.ed), Vec::<String>::new());
    assert_eq!(c.spans(bid), []);
}

/// Line 1 holds `"#ff0000"` from char 24 to 33 and line 2 `"#00ff00"` from
/// 47 to 56, each a Rust string literal.
const SOURCES: &str = "fn main() {\n    let a = \"#ff0000\";\n    let b = \"#00ff00\";\n}\n";

/// A source sorting after `colorizer` paints `"#ff` on line 1, starting one
/// char before the colorizer's span, and all of `#00ff00` on line 2,
/// starting with it.
const OTHER_SOURCES: &str = r##"(define-typed-command! "go" "" (lambda (pane)
  (set-scope-styles! (list (hashmap (make-default-comparator) 'scope "test.early" 'fg "#010203" 'bg "#040506")
                           (hashmap (make-default-comparator) 'scope "test.same" 'fg "#070809" 'bg "#0a0b0c")))
  (set-extra-highlights! pane "zz-early" (list (hashmap (make-default-comparator) 'start-char 24 'end-char 28 'scope "test.early")))
  (set-extra-highlights! pane "zz-same" (list (hashmap (make-default-comparator) 'start-char 48 'end-char 55 'scope "test.same")))))"##;

#[test]
fn spans_over_syntax_and_among_sources() {
    require_grammars(&["rust"]);
    let mut c = colorizer();
    attach_fixture_grammar(&mut c.ed, "rust", "tree_sitter_rust");
    let bid = c.open("a.rs", SOURCES);
    poll_until(
        &mut c.ed,
        |ed| {
            draw(ed);
            ed.settle();
        },
        |ed| ed.state.buffers.get(bid).current_layers().is_some(),
    );
    c.render();
    run(&mut c.ed, c.tmp.path(), OTHER_SOURCES);
    c.ed.execute_typed("go", None).unwrap();
    draw(&mut c.ed);

    let grid = c.ed.render_to_buf(crate::editor::run::HEADLESS_TERMINAL);
    let pid = c.ed.view.focused_pane();
    let size =
        c.ed.view
            .pane_hit(Position::new(0, 0))
            .expect("the pane starts at the origin")
            .size();
    let gutter = c.ed.state.pane_geometry(&c.ed.view, pid, size).gutter_width;
    let cell = |line: u16, column: u16| grid[(gutter + column, line)].style();
    let colors = |style: ResolvedStyle| (style.fg, style.bg);

    let string = c.style("string").fg;
    let red = colors(c.style("colorizer.bg.ff0000"));
    let green = colors(c.style("colorizer.bg.00ff00"));
    let early = colors(c.style("test.early"));
    assert_ne!(
        string, red.0,
        "premise: the literal's own text color differs"
    );

    // Line 1 starts at char 12: the quote at column 12, `#ff0000` at 13-19.
    assert_eq!(colors(cell(1, 12)), early, "the other source alone");
    for column in 13..16 {
        assert_eq!(colors(cell(1, column)), early, "the earlier start wins");
    }
    for column in 16..20 {
        assert_eq!(colors(cell(1, column)), red, "the colorizer over syntax");
    }
    assert_eq!(cell(1, 20).fg, string, "syntax alone");
    // Line 2 starts at char 35: `#00ff00` at columns 13-19.
    for column in 13..20 {
        assert_eq!(colors(cell(2, column)), green, "the same start: colorizer");
    }
    assert_eq!(cell(2, 20).fg, string, "syntax alone");
}

/// Line 0 opens the function the view is scrolled into, so a header row
/// draws it above the pane's body: its color is painted, chars 12 to 19.
#[test]
fn a_header_row_line_is_painted() {
    require_grammars(&["rust"]);
    let mut c = colorizer();
    let queries = QueryFiles::new(test_fixtures::grammar_query_path("rust")).with(
        hume_core::OptionalQuery::Context,
        test_fixtures::require_helix_query("rust", hume_core::OptionalQuery::Context.file_name()),
    );
    attach_fixture_grammar_with(&mut c.ed, "rust", "tree_sitter_rust", &queries);
    let text = format!(
        "fn a() {{ // #ff0000\n{}}}\n",
        "    let x = 1;\n".repeat(100)
    );
    let bid = c.open("a.rs", &text);
    poll_until(
        &mut c.ed,
        |ed| {
            draw(ed);
            ed.settle();
        },
        |ed| ed.state.buffers.get(bid).current_layers().is_some(),
    );
    seek_to_line(&mut c.ed, 60);
    c.render();
    let pid = c.ed.view.focused_pane();
    assert_eq!(
        super::super::scope_headers::drawn_lines(&mut c.ed, pid, 1),
        [0],
        "premise: a header row draws line 0"
    );
    assert!(
        c.ed.last_shown_lines[&pid].1.visible.start.index() > 0,
        "premise: the body starts below line 0"
    );

    assert_eq!(c.spans(bid), [span(12, 19, "colorizer.bg.ff0000")]);
}

/// `lines`, each followed by `\n`, and the span of each line paired with a color:
/// the whole line, scoped `colorizer.bg.<color>`.
fn whole_lines(lines: &[(&str, Option<&str>)]) -> (String, Vec<(usize, usize, String)>) {
    let mut text = String::new();
    let mut spans = Vec::new();
    for (line, color) in lines {
        let start = text.chars().count();
        text.push_str(line);
        if let Some(color) = color {
            spans.push(span(
                start,
                text.chars().count(),
                &format!("colorizer.bg.{color}"),
            ));
        }
        text.push('\n');
    }
    (text, spans)
}

/// Opens `lines` as one `.rs` buffer and asserts the spans `whole_lines`
/// gives for them.
fn assert_whole_lines(lines: &[(&str, Option<&str>)]) {
    let (text, expected) = whole_lines(lines);
    let mut c = colorizer();
    let bid = c.open("a.rs", &text);
    c.render();
    assert_eq!(c.spans(bid), expected);
}

#[test]
fn rgb_calls() {
    assert_whole_lines(&[
        ("rgb(255, 0, 0)", Some("ff0000")),
        ("rgba(255,0,0,0.5)", Some("ff0000")),
        ("rgb(255 0 0 / 50%)", Some("ff0000")),
        ("RGB(100%, 0%, 0%)", Some("ff0000")),
        ("rgb(100%, 50%, 0%)", Some("ff8000")),
        ("rgb(300 -5 0)", Some("ff0000")),
        ("rgb(255, 0%, 0)", None),
    ]);

    let mut c = colorizer();
    c.open("a.rs", "rgb(100%, 50%, 0%)\n");
    c.render();
    assert_eq!(c.style("colorizer.bg.ff8000").bg, Some(Rgb(0xff, 0x80, 0)));
}

#[test]
fn hsl_calls() {
    assert_whole_lines(&[
        ("hsl(120, 100%, 50%)", Some("00ff00")),
        ("hsl(120 100 50)", Some("00ff00")),
        ("hsl(0, 100%, 25%)", Some("800000")),
        ("hsl(240deg 100% 50%)", Some("0000ff")),
        ("hsl(0.6667turn 100% 50%)", Some("0000ff")),
        ("hsl(-120 100% 50%)", Some("0000ff")),
        ("hsl(4.18879rad 100% 50%)", Some("0000ff")),
        ("hsl(266.6667grad 100% 50%)", Some("0000ff")),
        ("hsla(120, 100%, 50%, 0.5)", Some("00ff00")),
    ]);
}

/// The three bytes a `colorizer.bg.rrggbb` scope names.
fn channels(scope: &str) -> [u8; 3] {
    let hex = scope
        .strip_prefix("colorizer.bg.")
        .expect("a background scope");
    [0, 2, 4].map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
}

#[test]
fn oklch_in_gamut() {
    let (text, expected) = whole_lines(&[
        ("oklch(1 0 0)", Some("ffffff")),
        ("oklch(0% 0 0)", Some("000000")),
        ("oklch(0.5 none 0)", Some("636363")),
        ("oklch(62.796% 0.25768 29.2339)", Some("ff0000")),
        ("oklch(86.644% 0.294827 142.4953)", Some("00ff00")),
        ("oklch(45.201% 0.313214 264.052)", Some("0000ff")),
        ("oklch(62.796% 64.42% 29.2339)", Some("ff0000")),
    ]);
    let mut c = colorizer();
    let bid = c.open("a.rs", &text);
    c.render();

    let spans = c.spans(bid);
    assert_eq!(spans.len(), expected.len());
    for (got, want) in spans.iter().zip(&expected) {
        assert_eq!((got.0, got.1), (want.0, want.1));
        let close = channels(&got.2)
            .iter()
            .zip(channels(&want.2))
            .all(|(g, w)| g.abs_diff(w) <= 1);
        assert!(close, "{} is within one per channel of {}", got.2, want.2);
    }
}

#[test]
fn oklch_gamut_mapped() {
    assert_whole_lines(&[
        ("oklch(63.7% 0.237 25.331)", Some("fb2c36")),
        ("oklch(62.3% 0.214 259.815)", Some("2b7fff")),
        ("oklch(72.3% 0.219 149.579)", Some("00c950")),
        ("oklch(70% 0.4 150)", Some("00c248")),
        ("oklch(90% 0.3 100)", Some("ffdf00")),
        ("oklch(120% 0.2 30)", Some("ffffff")),
    ]);
}

/// The start of each line: 0, 13, 36, 50, 57 and 63. The last four lines hold one
/// call: its name at char 41, its first argument's line ending at 49, the
/// next two lines' `0` at 54 and 61, its `)` at 65.
const SYNTAX: &str = "rgb(1e2 0 0)\nrgb(255 /* red */ 0 0)\n";

#[test]
fn css_syntax_details() {
    let mut c = colorizer();
    let bid = c.open("a.rs", SYNTAX);
    c.render();

    let red = "colorizer.bg.ff0000";
    assert_eq!(
        c.spans(bid),
        [span(0, 12, "colorizer.bg.640000"), span(13, 35, red)]
    );
}

#[test]
fn unpainted_calls() {
    assert_whole_lines(&[
        ("rgb(var(--r), 0, 0)", None),
        ("rgb(calc(1 + 1) 0 0)", None),
        ("rgb(from red r g b)", None),
        ("rgb (255 0 0)", None),
        ("myrgb(1, 2, 3)", None),
        ("rgb(1, 2)", None),
        ("rgb(255, 0 0)", None),
        ("hsl(none, 100%, 50%)", None),
        ("rgb(1e999 0 0)", None),
        ("rgb(255 , 0 , 0)", Some("ff0000")),
        ("rgb(255 0 0", None),
    ]);
}

/// A literal inside a call that fails, one right after another literal, and
/// a call name inside a word: the line starts are 0, 10 and 19.
const ADJACENT: &str = "rgb(#fff)\n#fff#000\nxrgb(1 2 3)\n";

#[test]
fn a_literal_starts_only_where_a_walk_from_the_line_start_would() {
    let mut c = colorizer();
    let bid = c.open("a.rs", ADJACENT);
    c.render();
    let white = "colorizer.bg.ffffff";
    assert_eq!(c.spans(bid), [span(4, 8, white), span(10, 14, white)]);

    let css = c.open("b.css", "rgb(255 /* red */ 0 0)\n-red\n");
    c.render();
    assert_eq!(c.spans(css), [span(0, 22, "colorizer.bg.ff0000")]);
}

#[test]
fn a_one_line_call_spans_name_through_paren() {
    let mut c = colorizer();
    let bid = c.open("a.rs", "color: rgb(0, 0, 255);\n");
    c.render();

    assert_eq!(c.spans(bid), [span(7, 21, "colorizer.bg.0000ff")]);
}

/// A theme: scope lines, a `[palette]` table and a table after it. The line
/// starts are 0, 43, 65, 148, 174, 175, 185, 203, 223, 243, 257, 274, 275
/// and 283.
const THEME: &str = "\"ui.text\" = { fg = \"white\", bg = 'brown' }\n\
                     \"comment\" = \"comment\"\n\
                     \"error\" = { underline = { color = \"rose\", style = \"curl\" }, \
                     modifiers = [\"bold\"] }\n\
                     \"hint\" = { fg = \"green\" }\n\
                     \n\
                     [palette]\n\
                     white = \"#F4EADC\"\n\
                     \"brown\" = '#140e0a'\n\
                     comment = \"#927C5F\"\n\
                     rose = \"#e55\"\n\
                     bold = \"#00ff00\"\n\
                     \n\
                     [other]\n\
                     green = \"#94B36A\"\n";

/// The hex literals of [`THEME`].
fn theme_literals() -> Vec<(usize, usize, String)> {
    vec![
        span(194, 201, "colorizer.bg.f4eadc"),
        span(214, 221, "colorizer.bg.140e0a"),
        span(234, 241, "colorizer.bg.927c5f"),
        span(251, 255, "colorizer.bg.ee5555"),
        span(265, 272, "colorizer.bg.00ff00"),
        span(292, 299, "colorizer.bg.94b36a"),
    ]
}

/// The quoted values of [`THEME`] that name an entry of its `[palette]`
/// table, then its hex literals. The scope key `"comment"`, the `"bold"` of
/// `modifiers`, `"curl"` and `"green"`, an entry of the table after the
/// palette, are not among them.
fn theme_names_and_literals() -> Vec<(usize, usize, String)> {
    let mut spans = vec![
        span(20, 25, "colorizer.bg.f4eadc"),
        span(34, 39, "colorizer.bg.140e0a"),
        span(56, 63, "colorizer.bg.927c5f"),
        span(100, 104, "colorizer.bg.ee5555"),
    ];
    spans.extend(theme_literals());
    spans
}

#[test]
fn palette_names_paint_in_quoted_values() {
    let mut c = colorizer();
    let bid = c.open("a.toml", THEME);
    c.render();

    assert_eq!(c.spans(bid), theme_names_and_literals());
    assert_eq!(
        c.style("colorizer.bg.ee5555").bg,
        Some(Rgb(0xee, 0x55, 0x55))
    );
}

#[test]
fn a_language_change_to_toml_paints_the_palette_names() {
    let mut c = colorizer();
    let bid = c.open("a.txt", THEME);
    c.render();
    assert_eq!(
        c.spans(bid),
        theme_literals(),
        "premise: a buffer with no language paints no palette name"
    );

    run_set(&mut c.ed, "buffer language=toml").unwrap();
    c.ed.settle();

    assert_eq!(c.spans(bid), theme_names_and_literals());
}

#[test]
fn a_toml_file_with_no_palette_table_paints_no_name() {
    let mut c = colorizer();
    let bid = c.open("a.toml", "\"a\" = \"x\"\nx = \"#ff0000\"\n");
    c.render();

    assert_eq!(c.spans(bid), [span(15, 22, "colorizer.bg.ff0000")]);
}

/// 200 scope lines of 22 chars with the newline, naming `sand` at 14, then
/// the palette: no view of the scope lines shows the table. The palette is
/// read for the first render and kept for the scroll.
#[test]
fn a_palette_below_the_view_is_read_once_per_text() {
    let line = "\"s\" = { fg = \"sand\" }\n";
    assert_eq!(line.chars().count(), 22, "premise: the scope line");
    let mut c = colorizer();
    let bid = c.open(
        "a.toml",
        &format!("{}[palette]\nsand = \"#D4A373\"\n", line.repeat(200)),
    );
    let pid = c.ed.view.focused_pane();

    for cursor in [0, 60] {
        seek_to_line(&mut c.ed, cursor);
        c.render();
        let shown = c.ed.last_shown_lines[&pid].1.visible;
        let shown = shown.start.index()..shown.end.index();
        assert!(
            shown.contains(&cursor) && shown.end <= 200,
            "premise: {shown:?} shows line {cursor} and no palette line"
        );
        let expected: Vec<_> = shown
            .map(|n| span(22 * n + 14, 22 * n + 18, "colorizer.bg.d4a373"))
            .collect();
        assert_eq!(c.spans(bid), expected);
        assert_eq!(c.calls(SEARCH_MARKER), 1, "after the view of line {cursor}");
    }
}

/// The key `x` of the palette entry, at 21, becomes `ax`, the name the scope
/// line uses.
#[test]
fn a_palette_edit_repaints_its_names() {
    let mut c = colorizer();
    let bid = c.open("a.toml", "\"a\" = \"ax\"\n[palette]\nx = \"#ff0000\"\n");
    c.render();
    let red = "colorizer.bg.ff0000";
    assert_eq!(c.spans(bid), [span(26, 33, red)]);

    seek_to_line(&mut c.ed, 2);
    c.press([key('i'), key('a'), key_esc()]);
    c.wait();

    assert_eq!(c.spans(bid), [span(7, 9, red), span(27, 34, red)]);
    assert_eq!(c.calls(ENTRIES_MARKER), 2);
}

/// An `a` typed at the start of the scope line moves both spans one char
/// right. The table is found again, and its entries are the ones read for
/// the first render.
#[test]
fn an_edit_outside_the_palette_table_keeps_its_entries() {
    let mut c = colorizer();
    let bid = c.open("a.toml", "\"a\" = \"x\"\n[palette]\nx = \"#ff0000\"\n");
    c.render();
    let red = "colorizer.bg.ff0000";
    assert_eq!(c.spans(bid), [span(7, 8, red), span(25, 32, red)]);
    assert_eq!(c.calls(ENTRIES_MARKER), 1, "premise: the first read");

    seek_to_line(&mut c.ed, 0);
    c.press([key('i'), key('a'), key_esc()]);
    c.wait();

    assert_eq!(c.spans(bid), [span(8, 9, red), span(26, 33, red)]);
    assert_eq!(c.calls(SEARCH_MARKER), 2);
    assert_eq!(c.calls(ENTRIES_MARKER), 1);
}

/// A scope line of 9 chars, then a palette table of 52 with its newlines:
/// a header of 9 and three entries of 13. A budget of 52 lets the first four
/// lines claim 44, and the last entry does not fit what is left.
const PALETTE_OF_52: &str =
    "\"a\" = \"x\"\n[palette]\nx = \"#ff0000\"\ny = \"#00ff00\"\nz = \"#0000ff\"\n";

#[test]
fn a_palette_table_over_the_render_budget_is_not_read() {
    let literals = [
        span(25, 32, "colorizer.bg.ff0000"),
        span(39, 46, "colorizer.bg.00ff00"),
    ];

    let mut named = vec![span(7, 8, "colorizer.bg.ff0000")];
    named.extend(literals.clone());

    for (budget, expected) in [(52, named), (51, literals.to_vec())] {
        let mut c = colorizer_with(Some(&format!(
            "(hashmap (make-default-comparator) 'max-render-chars {budget})"
        )));
        let bid = c.open("a.toml", PALETTE_OF_52);
        c.render();
        assert_eq!(c.spans(bid), expected, "with a budget of {budget}");
    }
}

/// With `toml` among the `'named-languages`, a quoted value the palette
/// names takes the palette's color, and `blue`, which it does not name, the
/// CSS one. The line starts are 0, 34 and 44.
#[test]
fn a_palette_name_wins_over_a_color_name() {
    let mut c = colorizer_with(Some(
        "(hashmap (make-default-comparator) 'named-languages '(\"toml\"))",
    ));
    let bid = c.open(
        "a.toml",
        "\"a\" = { fg = \"red\", bg = \"blue\" }\n[palette]\nred = \"#E5595A\"\n",
    );
    c.render();

    assert_eq!(
        c.spans(bid),
        [
            span(14, 17, "colorizer.bg.e5595a"),
            span(26, 30, "colorizer.bg.0000ff"),
            span(44, 47, "colorizer.bg.ff0000"),
            span(51, 58, "colorizer.bg.e5595a"),
        ]
    );
}

/// The span of the `nth` `needle` of `text`, which is ASCII, without the
/// `trim` chars at each of its ends, painted with background `hex`.
fn span_in(text: &str, needle: &str, nth: usize, trim: usize, hex: &str) -> (usize, usize, String) {
    let (at, _) = text
        .match_indices(needle)
        .nth(nth)
        .unwrap_or_else(|| panic!("no {needle:?} number {nth} in {text:?}"));
    span(
        at + trim,
        at + needle.len() - trim,
        &format!("colorizer.bg.{hex}"),
    )
}

/// The quoted value `needle`, quotes included, painted as the name it holds.
fn name_in(text: &str, needle: &str, hex: &str) -> (usize, usize, String) {
    span_in(text, needle, 0, 1, hex)
}

/// The first `needle`, a hex literal, painted with its own color.
fn literal_in(text: &str, needle: &str, hex: &str) -> (usize, usize, String) {
    span_in(text, needle, 0, 0, hex)
}

/// Each text is a TOML buffer: what its palette names, and which of its
/// quoted values and hex literals are painted.
#[test]
fn the_palette_is_read_by_the_table_and_entry_rules() {
    type Painted = fn(&str) -> Vec<(usize, usize, String)>;
    let cases: [(&str, &str, Painted); 10] = [
        (
            "a three-digit entry with no letter names its color, and stays unpainted itself",
            "\"s\" = \"black\"\n[palette]\nblack = \"#000\"\n",
            |t| vec![name_in(t, "\"black\"", "000000")],
        ),
        (
            "an entry whose value is no hex color names nothing",
            "\"s\" = \"x\"\n\"t\" = \"y\"\n[palette]\nx = \"#12345\"\ny = \"#ggg\"\nz = \"#ff0000\"\n",
            |t| vec![literal_in(t, "#ff0000", "ff0000")],
        ),
        (
            "a value with no closing quote is no name",
            "\"s\" = \"x\n[palette]\nx = \"#ff0000\"\n",
            |t| vec![literal_in(t, "#ff0000", "ff0000")],
        ),
        (
            "blanks around a key, its `=` and its value are optional",
            "z=\"a\"\ny =\t'b'\n[palette]   # the colors\n  a = \"#ff0000\"\n\tb\t=\t'#00ff00'\n",
            |t| {
                vec![
                    name_in(t, "\"a\"", "ff0000"),
                    name_in(t, "'b'", "00ff00"),
                    literal_in(t, "#ff0000", "ff0000"),
                    literal_in(t, "#00ff00", "00ff00"),
                ]
            },
        ),
        (
            "an indented table header ends the palette",
            "\"s\" = \"a\"\n\"t\" = \"b\"\n[palette]\na = \"#ff0000\"\n  [[more]]\nb = \"#00ff00\"\n",
            |t| {
                vec![
                    name_in(t, "\"a\"", "ff0000"),
                    literal_in(t, "#ff0000", "ff0000"),
                    literal_in(t, "#00ff00", "00ff00"),
                ]
            },
        ),
        (
            "a comment that looks like a header does not end the palette",
            "\"s\" = \"b\"\n[palette]\n# [not a table]\nb = \"#0000ff\"\n",
            |t| {
                vec![
                    name_in(t, "\"b\"", "0000ff"),
                    literal_in(t, "#0000ff", "0000ff"),
                ]
            },
        ),
        (
            "a dotted key is no entry",
            "\"s\" = \"a\"\n[palette]\na.b = \"#ff0000\"\na = \"#00ff00\"\n",
            |t| {
                vec![
                    name_in(t, "\"a\"", "00ff00"),
                    literal_in(t, "#ff0000", "ff0000"),
                    literal_in(t, "#00ff00", "00ff00"),
                ]
            },
        ),
        (
            "a quoted key names its color by the text between its quotes",
            "\"s\" = \"a b\"\n't' = 'c-d'\n[palette]\n\"a b\" = \"#ff0000\"\n'c-d' = \"#00ff00\"\n",
            |t| {
                vec![
                    span_in(t, "\"a b\"", 0, 1, "ff0000"),
                    span_in(t, "'c-d'", 0, 1, "00ff00"),
                    literal_in(t, "#ff0000", "ff0000"),
                    literal_in(t, "#00ff00", "00ff00"),
                ]
            },
        ),
        (
            "the header's name is matched in its own case",
            "\"s\" = \"a\"\n[Palette]\na = \"#ff0000\"\n",
            |t| vec![literal_in(t, "#ff0000", "ff0000")],
        ),
        (
            "blanks inside the header's brackets are allowed",
            "\"s\" = \"a\"\n[ palette ]\na = \"#ff0000\"\n",
            |t| {
                vec![
                    name_in(t, "\"a\"", "ff0000"),
                    literal_in(t, "#ff0000", "ff0000"),
                ]
            },
        ),
    ];
    for (rule, text, painted) in cases {
        let mut c = colorizer();
        let bid = c.open("a.toml", text);
        c.render();
        assert_eq!(c.spans(bid), painted(text), "{rule}");
    }
}

#[test]
fn a_language_change_from_toml_drops_the_palette_names() {
    let mut c = colorizer();
    let bid = c.open("a.toml", THEME);
    c.render();
    assert_eq!(
        c.spans(bid),
        theme_names_and_literals(),
        "premise: the palette names are painted"
    );

    run_set(&mut c.ed, "buffer language=rust").unwrap();
    c.ed.settle();

    assert_eq!(c.spans(bid), theme_literals());
}

/// Turned back on, the buffer reads its palette again.
#[test]
fn toggle_clears_and_restores_the_palette_names() {
    let mut c = colorizer();
    let bid = c.open("a.toml", THEME);
    c.render();
    assert_eq!(c.calls(ENTRIES_MARKER), 1, "premise: the first read");

    c.ed.execute_typed("toggle-colorizer", None).unwrap();
    c.ed.settle();
    assert_eq!(c.spans(bid), []);
    c.ed.execute_typed("toggle-colorizer", None).unwrap();
    c.ed.settle();

    assert_eq!(c.spans(bid), theme_names_and_literals());
    assert_eq!(c.calls(ENTRIES_MARKER), 2);
}

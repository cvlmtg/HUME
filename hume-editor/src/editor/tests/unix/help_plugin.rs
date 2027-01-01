// core:help end to end, against a small manual staged in the runtime, in the
// form the compiler writes: what a name finds, where the help pane opens, and following links inside it.
// Every expected line is found in the fixture page by its text.

use super::*;

const COMMAND_MODE: &str = "# Command mode

## Files

#### `:w`, `:write`

Save

#### `:w <path>`

Save as

#### `:w!`

Save, forcing

#### `:wa`, `:write-all`

Save every buffer

#### `:theme <name>`

Load a theme

#### `:sort`

Sort the selections

#### `:sort -r`, `:sort --reverse`

Sort them in reverse
";

const SETTINGS: &str = "# Settings

#### `theme`

Type: string
Default: `sand`

The theme

#### `wrap-mode`

Type: string
Default: `word`

How lines wrap; see [Files](command-mode.md#files)

## Statusline

#### `\"Mode\"`

The mode
";

const DEFAULT_KEYS: &str = "# Default Keys

#### `w`

Command: `select-next-word`

Select a word

## Insert mode

#### `Delete`

Delete the character under the cursor

## Pickers

#### `↓` / `Ctrl-n`

Select the next item

#### `Enter` (empty input)

Close the prompt

#### `Enter` (non-empty)

Run the command
";

const EDITOR_COMMANDS: &str = "# Editor Commands

#### `increment`

Default key: `Ctrl-a`

Add one

#### `fold-open`

Default key: `z o`

Open a fold

#### `fold-close`

Default key: `z c`

Close a fold

#### `select-next-word`

Default key: `w`

Select a word

#### `around-backtick`

Default key: `` m a ` ``

Select around backticks

#### `delete`

Default key: `d`

Delete the selection
";

const DEMO: &str = "# core:demo

## Configuration

#### `'mode`

Type: symbol
Default: `'a`

The mode

## Commands

#### `demo/goto`

Default key: `g d`

Go somewhere

## Graph

#### `@`

Scope: `warn`

The current revision
## Table rows

#### `G T j` or `G T Down`

Move the rows down
";

const BUFFERS: &str = "# Buffers, Panes & Selections

## Buffer text

#### `buffer-text`

The buffer's text

See [the site](HTTPS://a.io/b) or [a file](file:///tmp/x), <git+ssh://a.io>, <b>.
";

/// Every name the fixture defines, each place counted once.
const NAMES: usize = 25;

struct Help {
    ed: Editor,
    _guard: RuntimeDirs,
    _tmp: tempfile::TempDir,
}

/// An editor on `input`, `cols` by `rows` cells, with `core:help` loaded and
/// the fixture manual staged when `manual` is set.
fn help_editor(input: &str, cols: u16, rows: u16, manual: bool) -> Help {
    help_editor_on(editor_from(input), cols, rows, manual)
}

/// [`help_editor`] on a file `abc`, which `:q` on a help page can go back
/// to, as it skips a scratch.
fn help_editor_on_file(cols: u16, rows: u16) -> (Help, tempfile::TempPath) {
    let (ed, file) = editor_with_file("-[a]>bc\n", "abc\n");
    (help_editor_on(ed, cols, rows, true), file)
}

fn help_editor_on(mut ed: Editor, cols: u16, rows: u16, manual: bool) -> Help {
    let guard = RuntimeDirs::new();
    copy_core_plugin_files(&guard, "stdlib");
    copy_core_plugin_files(&guard, "help");
    if manual {
        let root = guard.runtime.path().join("manual");
        write_files(
            &root,
            &[
                ("reference/command-mode.md", COMMAND_MODE),
                ("reference/settings.md", SETTINGS),
                ("reference/default-keys.md", DEFAULT_KEYS),
                ("reference/editor-commands.md", EDITOR_COMMANDS),
                ("core-plugins/demo.md", DEMO),
                ("reference/plugin-api/buffers.md", BUFFERS),
            ],
        );
    }
    let tmp = tempfile::tempdir().unwrap();
    ed.state.dirs = guard.dirs();
    ed.resize_terminal(cols, rows);
    run(
        &mut ed,
        tmp.path(),
        "(load-plugin! \"core:stdlib\")\n(load-plugin! \"core:help\")",
    );
    ed.settle();
    Help {
        ed,
        _guard: guard,
        _tmp: tmp,
    }
}

fn help(ed: &mut Editor, line: &str) {
    type_cmd(ed, line);
    ed.settle();
}

/// The focused buffer's text.
fn shown(ed: &Editor) -> String {
    ed.state
        .buffers
        .get(ed.focused_buffer_id())
        .text()
        .to_string()
}

/// The focused pane's cursor line, 0-based.
fn cursor_line(ed: &Editor) -> usize {
    let head = ed.current_view().primary().head().offset().index();
    shown(ed).chars().take(head).filter(|&c| c == '\n').count()
}

/// The 0-based line of `page` that starts with `prefix`.
fn line_of(page: &str, prefix: &str) -> usize {
    page.lines()
        .position(|line| line.starts_with(prefix))
        .unwrap_or_else(|| panic!("no line starts with {prefix}"))
}

fn tab_panes(ed: &Editor) -> Vec<hume_core::PaneId> {
    ed.view.focused_layout().tree().leaves()
}

#[test]
fn a_name_and_its_alias_land_on_the_same_row() {
    let mut h = help_editor("-[a]>bc\n", 200, 61, true);
    let row = line_of(COMMAND_MODE, "#### `:w`, `:write`");

    help(&mut h.ed, ":help write");
    assert_eq!(shown(&h.ed), COMMAND_MODE);
    assert_eq!(cursor_line(&h.ed), row);

    help(&mut h.ed, ":help :w");
    assert!(
        h.ed.state.input.picker().is_none(),
        "the variant rows below `:w` are no second place"
    );
    assert_eq!(shown(&h.ed), COMMAND_MODE);
    assert_eq!(cursor_line(&h.ed), row);
}

#[test]
fn a_name_on_a_plugin_api_page_is_found() {
    let mut h = help_editor("-[a]>bc\n", 200, 61, true);

    help(&mut h.ed, ":help buffer-text");

    assert_eq!(shown(&h.ed), BUFFERS, "{:?}", error_log(&h.ed));
    assert_eq!(cursor_line(&h.ed), line_of(BUFFERS, "#### `buffer-text`"));
}

#[test]
fn h_is_short_for_help() {
    let mut h = help_editor("-[a]>bc\n", 200, 61, true);

    help(&mut h.ed, ":h write");

    assert_eq!(shown(&h.ed), COMMAND_MODE, "{:?}", error_log(&h.ed));
    assert_eq!(
        cursor_line(&h.ed),
        line_of(COMMAND_MODE, "#### `:w`, `:write`")
    );
}

#[test]
fn help_and_its_alias_are_one_row_of_the_command_menu() {
    let mut h = help_editor("-[a]>bc\n", 200, 61, true);

    keys(&mut h.ed, ":h");

    insta::assert_snapshot!(command_menu_text(&h.ed), @"help (h) | (core:help, not loaded)");
}

#[test]
fn a_name_twice_in_one_row_is_one_place() {
    let mut h = help_editor("-[a]>bc\n", 200, 61, true);

    help(&mut h.ed, ":help sort");

    assert!(
        h.ed.state.input.picker().is_none(),
        "{:?}",
        picker_rows(&h.ed)
    );
    assert_eq!(cursor_line(&h.ed), line_of(COMMAND_MODE, "#### `:sort`"));
}

#[test]
fn a_key_sequence_is_listed_whole() {
    let mut h = help_editor("-[a]>bc\n", 200, 61, true);

    help(&mut h.ed, ":help");

    let rows = picker_rows(&h.ed);
    for name in ["G T j", "G T Down"] {
        assert!(
            rows.contains(&format!("{name}  (core:demo › Table rows)")),
            "{rows:?}"
        );
    }
    assert!(!rows.iter().any(|row| row.starts_with("G  ")), "{rows:?}");
}

#[test]
fn a_name_in_two_places_opens_a_picker_of_both() {
    let mut h = help_editor("-[a]>bc\n", 200, 61, true);

    help(&mut h.ed, ":help theme");

    let rows = picker_rows(&h.ed);
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(
        rows.iter().any(|row| row.contains("Command mode")),
        "{rows:?}"
    );
    assert!(rows.iter().any(|row| row.contains("Settings")), "{rows:?}");
}

#[test]
fn an_option_and_an_element_are_found_without_their_quotes() {
    let mut h = help_editor("-[a]>bc\n", 200, 61, true);

    help(&mut h.ed, ":help mode");
    assert_eq!(shown(&h.ed), DEMO);
    assert_eq!(cursor_line(&h.ed), line_of(DEMO, "#### `'mode`"));

    help(&mut h.ed, ":help Mode");
    assert_eq!(shown(&h.ed), SETTINGS);
    assert_eq!(cursor_line(&h.ed), line_of(SETTINGS, "#### `\"Mode\"`"));
}

#[test]
fn a_picker_row_dims_its_page_and_section() {
    let mut h = help_editor("-[a]>bc\n", 200, 61, true);

    help(&mut h.ed, ":help theme");
    frame(&mut h.ed, 200, 61);

    assert_eq!(
        picker_rows(&h.ed),
        ["theme  (Command mode › Files)", "theme  (Settings)"]
    );
    assert_picker_styles(
        &mut h.ed,
        &[
            (None, &[(7, 29, "comment", None)][..]),
            (None, &[(7, 17, "comment", None)][..]),
        ],
    );
}

#[test]
fn an_unknown_name_is_an_error() {
    let mut h = help_editor("-[a]>bc\n", 200, 61, true);

    help(&mut h.ed, ":help nope");

    assert!(
        has_error(&h.ed, "no manual entry for nope"),
        "{:?}",
        error_log(&h.ed)
    );
}

#[test]
fn a_bare_cursor_opens_a_picker_of_every_name() {
    let mut h = help_editor("-[a]>bc\n", 200, 61, true);

    help(&mut h.ed, ":help");

    assert_eq!(picker_rows(&h.ed).len(), NAMES);
}

#[test]
fn a_selection_is_looked_up() {
    let mut h = help_editor("-[write]> it\n", 200, 61, true);

    help(&mut h.ed, ":help");

    assert_eq!(shown(&h.ed), COMMAND_MODE);
    assert_eq!(
        cursor_line(&h.ed),
        line_of(COMMAND_MODE, "#### `:w`, `:write`")
    );
}

#[test]
fn help_opens_in_a_stacked_split_and_reuses_its_pane() {
    let mut h = help_editor("-[a]>bc\n", 200, 61, true);
    let first = h.ed.view.focused_pane();

    help(&mut h.ed, ":help write");
    let help_pane = h.ed.view.focused_pane();
    assert_eq!(tab_panes(&h.ed).len(), 2);
    let size = h.ed.state.pane_size(&h.ed.view, help_pane);
    assert_eq!(size.width(), 200, "stacked, even in a wide pane: {size:?}");
    assert!(size.height() < 50, "stacked: {size:?}");

    h.ed.state.focus.set_for_test(&mut h.ed.view, first);
    help(&mut h.ed, ":help wa");
    assert_eq!(tab_panes(&h.ed).len(), 2, "the help pane is reused");
    assert_eq!(h.ed.view.focused_pane(), help_pane, "and focused");
    assert_eq!(cursor_line(&h.ed), line_of(COMMAND_MODE, "#### `:wa`"));
}

#[test]
fn q_on_the_help_pane_closes_it() {
    let (mut h, _file) = help_editor_on_file(200, 61);
    let file = h.ed.focused_buffer_id();
    help(&mut h.ed, ":help write");
    assert_eq!(tab_panes(&h.ed).len(), 2, "setup");

    help(&mut h.ed, ":q");

    assert_eq!(tab_panes(&h.ed).len(), 1, "{:?}", error_log(&h.ed));
    assert_eq!(h.ed.focused_buffer_id(), file);
}

/// A pane too small to split shows the page itself, and `:q` takes it back
/// to the file.
#[test]
fn help_shows_in_a_pane_too_small_to_split() {
    let (mut h, _file) = help_editor_on_file(80, 7);
    let file = h.ed.focused_buffer_id();
    frame(&mut h.ed, 80, 7);

    help(&mut h.ed, ":help write");
    assert_eq!(tab_panes(&h.ed).len(), 1);
    assert_eq!(shown(&h.ed), COMMAND_MODE, "{:?}", error_log(&h.ed));

    help(&mut h.ed, ":q");
    assert_eq!(h.ed.focused_buffer_id(), file);
}

#[test]
fn a_link_is_followed_and_history_goes_back_and_forward() {
    let mut h = help_editor("-[a]>bc\n", 200, 61, true);
    let wrap_row = line_of(SETTINGS, "#### `wrap-mode`");
    let files = line_of(COMMAND_MODE, "## Files");

    let link_row = line_of(SETTINGS, "How lines wrap");

    help(&mut h.ed, ":help wrap-mode");
    assert_eq!(cursor_line(&h.ed), wrap_row);
    press(&mut h.ed, &format!("{}jf[", link_row - wrap_row));
    h.ed.feed_event(key_enter());
    h.ed.settle();
    assert_eq!(shown(&h.ed), COMMAND_MODE, "{:?}", error_log(&h.ed));
    assert_eq!(cursor_line(&h.ed), files);

    press(&mut h.ed, "[");
    h.ed.settle();
    assert_eq!(shown(&h.ed), SETTINGS);
    assert_eq!(cursor_line(&h.ed), link_row);

    press(&mut h.ed, "]");
    h.ed.settle();
    assert_eq!(shown(&h.ed), COMMAND_MODE);
    assert_eq!(cursor_line(&h.ed), files);
}

#[test]
fn a_missing_manual_is_an_error() {
    let mut h = help_editor("-[a]>bc\n", 200, 61, false);

    help(&mut h.ed, ":help write");

    assert!(
        has_error(&h.ed, "the manual is missing"),
        "{:?}",
        error_log(&h.ed)
    );
}

/// Opens the fixture's buffers page with the cursor on the link whose target
/// starts with `target`, and follows it.
fn follow_outside_link(h: &mut Help, target: &str) {
    help(&mut h.ed, ":help buffer-text");
    let at = BUFFERS[..BUFFERS.find(target).unwrap()].chars().count();
    let page = shown(&h.ed);
    assert!(page.starts_with(BUFFERS.trim_end()), "{page}");
    let marked: String = page
        .chars()
        .enumerate()
        .map(|(i, c)| {
            if i == at {
                format!("-[{c}]>")
            } else {
                c.to_string()
            }
        })
        .collect();
    select_marked(&mut h.ed, &marked);
    h.ed.feed_event(key_enter());
}

#[test]
fn a_web_link_of_a_page_opens_in_the_system_app_and_another_scheme_raises() {
    let mut h = help_editor("-[a]>bc\n", 200, 61, true);
    let _bin = stub_openers(&mut h.ed, PRINT_AND_FAIL);
    follow_outside_link(&mut h, "HTTPS:");
    assert_eq!(opener_received(&mut h.ed), "HTTPS://a.io/b");

    follow_outside_link(&mut h, "file:");
    assert!(
        has_error(&h.ed, "opens only http, https and mailto links, not file:"),
        "{:?}",
        error_log(&h.ed)
    );

    follow_outside_link(&mut h, "git+ssh:");
    assert!(
        has_error(
            &h.ed,
            "opens only http, https and mailto links, not git+ssh:"
        ),
        "{:?}",
        error_log(&h.ed)
    );

    follow_outside_link(&mut h, "b>.");
    assert_eq!(
        h.ed.state.status_msg.text(),
        Some("help: no link under the cursor")
    );
}

/// Every link a page of the compiled manual holds, outside code, names a
/// page of it and, with an anchor, one of that page's headings.
#[test]
fn every_link_of_the_manual_names_a_page_and_heading() {
    let guard = RuntimeDirs::new();
    copy_core_plugin_files(&guard, "stdlib");
    let manual = Path::new(env!("CARGO_MANIFEST_DIR")).join("../runtime/manual");
    copy_tree(&manual, &guard.runtime.path().join("manual"));
    let probe = r##"(include "../help/lib/index.scm")
(include "../help/lib/links.scm")
(define (targets page)
  (append-map
    (lambda (line)
      (filter (lambda (target) (and target (not (call! "stdlib/url?" target))))
              (map (lambda (span) (help/link-at line (car span)))
                   (string-matches (help/without-code line) help/link-pattern))))
    (help/page-lines page)))
(define (broken? page target)
  (guard (e (#t #t))
    (and (string-contains target "#") (zero? (cdr (help/link-place page target))))))
(define-typed-command! "check-links" ""
  (lambda (pane page)
    (let* ([links (map (lambda (t) (cons page t)) (targets page))]
           [broken (filter (lambda (link) (broken? (car link) (cdr link))) links)])
      (log! 'info (string-append (number->string (length links)) " links; broken:"
                                 (string-join (map (lambda (link) (string-append (car link) " " (cdr link)))
                                                   broken)
                                              ", "))))))"##;
    write_core_plugin(&guard, "help-probe", probe);
    copy_core_plugin_files(&guard, "help");
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bc\n");
    ed.state.dirs = guard.dirs();
    run(
        &mut ed,
        tmp.path(),
        "(load-plugin! \"core:stdlib\")\n(load-plugin! \"core:help-probe\")",
    );
    let mut checked = 0;
    let mut broken = Vec::new();
    for page in manual_pages(&manual, "") {
        type_cmd(&mut ed, &format!(":check-links {page}"));
        ed.settle();
        let report = ed.state.status_msg.text().unwrap_or_default().to_owned();
        let (count, page_broken) = report
            .split_once(" links; broken:")
            .unwrap_or_else(|| panic!("{page}: {report:?} {:?}", error_log(&ed)));
        checked += count.parse::<usize>().unwrap();
        if !page_broken.is_empty() {
            broken.push(page_broken.to_owned());
        }
    }
    assert!(
        broken.is_empty(),
        "links naming no page or heading: {broken:?}"
    );
    assert!(checked > 500, "{checked} links checked");
}

/// The pages under `dir`, each as its `/`-separated path from the manual's
/// folder, which `prefix` holds for `dir` itself.
fn manual_pages(dir: &Path, prefix: &str) -> Vec<String> {
    let mut pages = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        if path.is_dir() {
            pages.extend(manual_pages(&path, &format!("{prefix}{name}/")));
        } else if name.ends_with(".md") {
            pages.push(format!("{prefix}{name}"));
        }
    }
    pages
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_tree(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

/// With `core:markdown` loaded, its keymap joins the help buffer's, and
/// `Enter`, `[` and `]` still move through help.
#[test]
fn help_keys_work_with_core_markdown_loaded() {
    let mut h = help_editor("-[a]>bc\n", 200, 61, true);
    copy_core_plugin_files(&h._guard, "markdown");
    run(&mut h.ed, h._tmp.path(), "(load-plugin! \"core:markdown\")");
    h.ed.settle();
    let files = line_of(COMMAND_MODE, "## Files");
    let down = line_of(SETTINGS, "How lines wrap") - line_of(SETTINGS, "#### `wrap-mode`");

    help(&mut h.ed, ":help wrap-mode");
    press(&mut h.ed, &format!("{down}jf["));
    h.ed.feed_event(key_enter());
    h.ed.settle();
    assert_eq!(shown(&h.ed), COMMAND_MODE, "{:?}", error_log(&h.ed));
    assert_eq!(cursor_line(&h.ed), files);

    press(&mut h.ed, "[");
    h.ed.settle();
    assert_eq!(shown(&h.ed), SETTINGS);

    press(&mut h.ed, "]");
    h.ed.settle();
    assert_eq!(cursor_line(&h.ed), files);
}

/// Closing the help pane keeps the `[help]` buffer open, shown nowhere:
/// `:help` opens a new pane on it.
#[test]
fn help_opens_again_after_its_pane_is_closed() {
    let mut h = help_editor("-[a]>bc\n", 200, 61, true);
    help(&mut h.ed, ":help write");
    h.ed.execute_keymap_command("pane-close", Count::UNTYPED, false);
    h.ed.settle();
    assert_eq!(tab_panes(&h.ed).len(), 1, "setup: the help pane is closed");

    help(&mut h.ed, ":help wa");

    assert_eq!(shown(&h.ed), COMMAND_MODE, "{:?}", error_log(&h.ed));
    assert_eq!(cursor_line(&h.ed), line_of(COMMAND_MODE, "#### `:wa`"));
}

#[test]
fn every_spelling_of_a_key_finds_the_command_it_runs_by_default() {
    let mut h = help_editor("-[a]>bc\n", 200, 61, true);
    let increment = line_of(EDITOR_COMMANDS, "#### `increment`");

    for key in ["ctrl-a", "c-a", "Ctrl-a", "C-a"] {
        help(&mut h.ed, &format!(":help {key}"));
        assert_eq!(
            shown(&h.ed),
            EDITOR_COMMANDS,
            "{key}: {:?}",
            error_log(&h.ed)
        );
        assert_eq!(cursor_line(&h.ed), increment, "{key}");
    }
    for key in ["g d", "gd"] {
        help(&mut h.ed, &format!(":help {key}"));
        assert_eq!(shown(&h.ed), DEMO, "{key}: {:?}", error_log(&h.ed));
        assert_eq!(
            cursor_line(&h.ed),
            line_of(DEMO, "#### `demo/goto`"),
            "{key}"
        );
    }
    help(&mut h.ed, ":help m a `");
    assert_eq!(shown(&h.ed), EDITOR_COMMANDS, "{:?}", error_log(&h.ed));
    assert_eq!(
        cursor_line(&h.ed),
        line_of(EDITOR_COMMANDS, "#### `around-backtick`")
    );
}

/// Shift with a letter is the uppercase letter, whichever way the query, the
/// binding or the manual writes it.
#[test]
fn shift_with_a_letter_finds_the_uppercase_key() {
    let bound: [(&str, &[&str]); 2] = [
        ("ctrl-shift-k", &["ctrl-shift-k", "ctrl-K", "ctrl-shift-K"]),
        ("É", &["É", "shift-É"]),
    ];
    for (key, queries) in bound {
        let mut h = help_editor("-[a]>bc\n", 200, 61, true);
        run(
            &mut h.ed,
            h._tmp.path(),
            &format!("(bind-key! 'normal \"{key}\" \"increment\")"),
        );
        for query in queries {
            help(&mut h.ed, &format!(":help {query}"));
            assert_eq!(
                shown(&h.ed),
                EDITOR_COMMANDS,
                "{query}: {:?}",
                error_log(&h.ed)
            );
            assert_eq!(
                cursor_line(&h.ed),
                line_of(EDITOR_COMMANDS, "#### `increment`"),
                "{query}"
            );
        }
    }
}

#[test]
fn a_rebound_key_offers_its_default_and_its_current_command() {
    let mut h = help_editor("-[a]>bc\n", 200, 61, true);
    run(
        &mut h.ed,
        h._tmp.path(),
        "(bind-key! 'normal \"z o\" \"fold-close\")",
    );

    help(&mut h.ed, ":help zo");

    let rows = picker_rows(&h.ed);
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(
        rows.iter()
            .any(|row| row.contains("fold-open") && row.contains("default")),
        "{rows:?}"
    );
    assert!(
        rows.iter()
            .any(|row| row.contains("fold-close") && row.contains("current")),
        "{rows:?}"
    );
}

#[test]
fn a_key_bound_by_the_config_finds_the_command_it_runs() {
    let mut h = help_editor("-[a]>bc\n", 200, 61, true);
    run(
        &mut h.ed,
        h._tmp.path(),
        "(bind-key! 'normal \"ctrl-y\" \"fold-open\")",
    );

    help(&mut h.ed, ":help c-y");

    assert_eq!(shown(&h.ed), EDITOR_COMMANDS, "{:?}", error_log(&h.ed));
    assert_eq!(
        cursor_line(&h.ed),
        line_of(EDITOR_COMMANDS, "#### `fold-open`")
    );
}

#[test]
fn a_key_running_a_command_the_manual_lacks_is_an_error() {
    let mut h = help_editor("-[a]>bc\n", 200, 61, true);
    run(
        &mut h.ed,
        h._tmp.path(),
        "(bind-key! 'normal \"ctrl-y\" \"move-left\")",
    );

    help(&mut h.ed, ":help ctrl-y");

    assert!(
        has_error(&h.ed, "ctrl-y runs move-left, which has no manual entry"),
        "{:?}",
        error_log(&h.ed)
    );
}

#[test]
fn a_key_table_row_naming_no_command_defines_its_keys() {
    let mut h = help_editor("-[a]>bc\n", 200, 61, true);

    help(&mut h.ed, ":help down");
    assert_eq!(shown(&h.ed), DEFAULT_KEYS, "{:?}", error_log(&h.ed));
    assert_eq!(cursor_line(&h.ed), line_of(DEFAULT_KEYS, "#### `↓`"));

    help(&mut h.ed, ":help enter");
    assert!(
        h.ed.state.input.picker().is_none(),
        "rows next to each other naming one key are one place"
    );
    assert_eq!(cursor_line(&h.ed), line_of(DEFAULT_KEYS, "#### `Enter`"));
}

#[test]
fn a_name_that_is_also_a_key_offers_both() {
    let mut h = help_editor("-[a]>bc\n", 200, 61, true);

    help(&mut h.ed, ":help w");

    let rows = picker_rows(&h.ed);
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(
        rows.iter().any(|row| row.contains("Command mode")),
        "{rows:?}"
    );
    assert!(
        rows.iter()
            .any(|row| row.contains("select-next-word") && row.contains("Editor Commands")),
        "{rows:?}"
    );
}

#[test]
fn a_term_that_is_a_command_and_a_key_offers_both() {
    let mut h = help_editor("-[a]>bc\n", 200, 61, true);

    help(&mut h.ed, ":help delete");

    let rows = picker_rows(&h.ed);
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(
        rows.iter().any(|row| row.contains("Editor Commands")),
        "{rows:?}"
    );
    assert!(
        rows.iter()
            .any(|row| row.contains("Default Keys") && row.contains("Insert mode")),
        "{rows:?}"
    );
}

#[test]
fn the_term_of_any_block_is_found() {
    let mut h = help_editor("-[a]>bc\n", 200, 61, true);

    help(&mut h.ed, ":help @");

    assert_eq!(shown(&h.ed), DEMO, "{:?}", error_log(&h.ed));
    assert_eq!(cursor_line(&h.ed), line_of(DEMO, "#### `@`"));
}

#[test]
fn a_help_page_wraps_at_its_indent_whatever_the_global_setting() {
    let mut h = help_editor("-[a]>bc\n", 200, 61, true);
    run_set(&mut h.ed, "global wrap-mode=none").expect(":set global wrap-mode=none");

    help(&mut h.ed, ":help write");
    type_cmd(&mut h.ed, ":get buffer wrap-mode");

    assert_eq!(
        h.ed.state.status_msg.text(),
        Some("wrap-mode=indent"),
        "{:?}",
        error_log(&h.ed)
    );
}

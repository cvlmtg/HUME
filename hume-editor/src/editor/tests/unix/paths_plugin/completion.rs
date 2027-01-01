//! Completing a local path in Insert mode, in every buffer.

use super::*;

/// The project's editor on `docs/<name>` holding `marked`'s text, in Insert
/// mode before the cursor `marked` marks.
fn inserting(name: &str, marked: &str) -> Project {
    let mut p = project();
    p.open(&format!("docs/{name}"), marked);
    p.ed.feed_key(key('i'));
    p
}

/// What the menu lists once `typed` follows `marked`'s cursor.
fn listed(marked: &str, typed: &str) -> Vec<String> {
    let mut p = inserting("a.txt", marked);
    press(&mut p.ed, typed);
    menu_labels(&p.ed)
}

#[test]
fn a_slash_lists_the_folder_whatever_the_buffers_language() {
    for name in ["a.rs", "a.txt"] {
        let mut p = inserting(name, "see notes-[\n]>");
        press(&mut p.ed, "/");
        assert_eq!(menu_labels(&p.ed), ["todo.txt"], "{name}");
        p.ed.feed_key(key_enter());
        assert_eq!(text(&p.ed), "see notes/todo.txt\n", "{name}");
    }
}

#[test]
fn a_slash_lists_the_working_directorys_folder_in_a_buffer_with_no_file() {
    let mut p = project();
    p.open_unsaved("see src-[\n]>");
    p.ed.feed_key(key('i'));
    press(&mut p.ed, "/");
    assert_eq!(menu_labels(&p.ed), ["bin/", "lib.rs"]);
    press(&mut p.ed, "l");
    p.ed.feed_key(key_enter());
    assert_eq!(text(&p.ed), "see src/lib.rs\n");
}

#[test]
fn a_folder_beside_the_file_comes_before_the_working_directorys() {
    let mut p = inserting("a.txt", "see src-[\n]>");
    press(&mut p.ed, "/");
    assert_eq!(menu_labels(&p.ed), ["bin/", "lib.rs"]);
    p.ed.feed_key(key_esc());
    p.write(&["docs/src/near.rs"]);
    trigger_completion(&mut p.ed);
    assert_eq!(menu_labels(&p.ed), ["near.rs"]);
}

#[test]
fn a_dot_and_two_dots_name_the_files_folder_and_its_parent() {
    assert_eq!(
        listed("-[\n]>", "./"),
        ["a.txt", "guide.txt", "img/", "notes/"]
    );
    assert_eq!(listed("-[\n]>", "../"), ["docs/", "main.rs", "src/"]);
}

#[test]
fn an_absolute_path_lists_its_folder() {
    let mut p = project();
    let marked = format!("{}/src-[\n]>", p.root.display());
    p.open("docs/a.txt", &marked);
    p.ed.feed_key(key('i'));
    press(&mut p.ed, "/b");
    assert_eq!(menu_labels(&p.ed), ["bin/", "lib.rs"]);
}

#[test]
fn a_tilde_names_the_home_folder() {
    let mut p = project();
    let folder = p.home_path("src");
    p.open("docs/a.txt", &format!("{folder}-[\n]>"));
    p.ed.feed_key(key('i'));
    press(&mut p.ed, "/");
    assert_eq!(menu_labels(&p.ed), ["bin/", "lib.rs"]);
}

#[test]
fn a_dot_after_the_slash_lists_the_hidden_files() {
    assert_eq!(listed("-[\n]>", "../src/."), [".hidden"]);
}

/// Erases the last character, then types `typed`: what the menu lists after
/// each.
fn erase_then_type(p: &mut Project, typed: &str) -> [Vec<String>; 2] {
    p.ed.feed_key(key_backspace());
    p.ed.settle();
    let erased = menu_labels(&p.ed);
    press(&mut p.ed, typed);
    [erased, menu_labels(&p.ed)]
}

#[test]
fn erasing_a_name_lists_the_folder_for_the_next_one() {
    let mut p = inserting("a.txt", "-[\n]>");
    press(&mut p.ed, "../src/r");
    assert_eq!(
        erase_then_type(&mut p, "."),
        [vec!["bin/", "lib.rs"], vec![".hidden"]]
    );
    assert_eq!(
        erase_then_type(&mut p, "n"),
        [vec!["bin/", "lib.rs"], vec!["bin/"]]
    );
}

#[test]
fn accepting_a_folder_leaves_its_slash_to_be_typed() {
    let mut p = inserting("a.txt", "-[\n]>");
    press(&mut p.ed, "../s");
    p.ed.feed_key(key_enter());
    assert_eq!(text(&p.ed), "../src\n");
    press(&mut p.ed, "/");
    assert_eq!(menu_labels(&p.ed), ["bin/", "lib.rs"]);
}

#[test]
fn a_path_starts_after_the_quote_or_bracket_before_it() {
    for (marked, accepted) in [
        ("open(\"notes-[\"]>)\n", "open(\"notes/todo.txt\")\n"),
        ("path=notes-[\n]>", "path=notes/todo.txt\n"),
        ("[notes-[]]>\n", "[notes/todo.txt]\n"),
        ("x:notes-[\n]>", "x:notes/todo.txt\n"),
        ("see “notes-[”]>\n", "see “notes/todo.txt”\n"),
        ("「notes-[」]>\n", "「notes/todo.txt」\n"),
    ] {
        let mut p = inserting("a.txt", marked);
        press(&mut p.ed, "/");
        assert_eq!(menu_labels(&p.ed), ["todo.txt"], "{marked:?}");
        p.ed.feed_key(key_enter());
        assert_eq!(text(&p.ed), accepted);
    }
}

#[test]
fn a_slash_in_text_that_is_no_path_opens_no_menu() {
    for (marked, typed) in [
        ("-[\n]>", "//"),
        ("a -[\n]>", "/ b"),
        ("<-[\n]>", "/"),
        ("https:-[\n]>", "//"),
        ("width-[\n]>", "/2"),
        ("notes/-[\n]>", "/"),
        ("-[\n]>", "gone/../"),
    ] {
        let mut p = inserting("a.txt", marked);
        let before = status(&p.ed);
        for ch in typed.chars() {
            p.ed.feed_key(key(ch));
            p.ed.settle();
            assert!(
                p.ed.state.input.buffer_completion().is_none(),
                "{marked:?} then {ch:?}"
            );
        }
        assert_eq!(status(&p.ed), before, "{marked:?}");
        assert_eq!(error_log(&p.ed), Vec::<String>::new());
        assert_eq!(warning_log(&p.ed), Vec::<String>::new());
    }
}

#[test]
fn ctrl_space_after_a_bare_word_lists_no_files() {
    let mut p = inserting("a.txt", "gui-[\n]>");
    trigger_completion(&mut p.ed);
    assert_eq!(menu_labels(&p.ed), Vec::<String>::new());
}

#[test]
fn typing_past_the_first_character_reads_the_folder_once() {
    let mut p = inserting("a.txt", "notes-[\n]>");
    press(&mut p.ed, "/t");
    assert_eq!(menu_labels(&p.ed), ["todo.txt"]);
    p.write(&["docs/notes/toast.txt"]);
    press(&mut p.ed, "o");
    assert_eq!(menu_labels(&p.ed), ["todo.txt"]);
}

/// A typed character other than `/` must not call the source.
#[test]
fn only_a_slash_calls_the_source() {
    let mut p = project();
    p.open("docs/a.rs", "-[\n]>");
    let bid = p.ed.focused_buffer_id();
    let firing: String = (' '..='~')
        .filter(|&ch| !p.ed.state.triggered_by(ch, bid).completions.is_empty())
        .collect();
    assert_eq!(firing, "/");
}

#[test]
fn a_capital_in_the_folder_leaves_the_name_matched_in_either_case() {
    let mut p = project();
    p.write(&["docs/Papers/Report.pdf"]);
    p.open("docs/a.txt", "-[\n]>");
    p.ed.feed_key(key('i'));
    press(&mut p.ed, "Papers/rep");
    assert_eq!(menu_labels(&p.ed), ["Report.pdf"]);
    p.ed.feed_key(key_enter());
    assert_eq!(text(&p.ed), "Papers/Report.pdf\n");
}

#[test]
fn accepting_with_several_cursors_keeps_the_folder_before_each() {
    let mut p = inserting("a.txt", "see img-{\n}>src-[\n]>");
    press(&mut p.ed, "/");
    p.ed.feed_key(key_enter());
    assert_eq!(text(&p.ed), "see img/logo.png\nsrc/logo.png\n");
}

#[test]
fn repeating_an_accepted_path_keeps_the_folder_before_the_cursor() {
    let mut p = inserting("a.txt", "see img-[\n]>src\n");
    press(&mut p.ed, "/");
    p.ed.feed_keys([key_enter(), key_esc()]);
    select_marked(&mut p.ed, "see img/logo.png\nsrc-[\n]>");
    p.ed.feed_key(key('.'));
    assert_eq!(text(&p.ed), "see img/logo.png\nsrc/logo.png\n");
}

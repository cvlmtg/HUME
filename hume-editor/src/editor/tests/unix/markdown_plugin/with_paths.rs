//! `core:paths`' own command and completion in a Markdown buffer, where the
//! plugin has told it what a link is.

use super::*;

/// The plugin's editor on `a.md` holding `marked`, selected as it marks,
/// beside `notes/my todo.md`.
fn on(marked: &str) -> Preview {
    let mut p = preview();
    p.write_notes(&["my todo.md"]);
    std::fs::write(
        p.tmp.path().join("notes/my todo.md"),
        "# Todo\n\n## Today\n",
    )
    .unwrap();
    p.open_marked("a.md", marked);
    p
}

fn follow(p: &mut Preview) -> String {
    call_result(&mut p.ed, p.tmp.path(), "paths/follow-link")
}

#[test]
fn a_link_is_followed_from_its_text_as_the_markdown_command_follows_it() {
    let mut p = on("[-[s]>ee](notes/my%20todo.md#today)\n");
    assert_eq!(follow(&mut p), "t");
    p.parse();
    assert_eq!(state(&p.ed), "# Todo\n\n-[#]># Today\n");

    let mut p = on("[-[s]>ee](#part)\n\n# Part\n");
    assert_eq!(follow(&mut p), "t");
    assert_eq!(state(&p.ed), "[see](#part)\n\n-[#]> Part\n");

    let mut p = on("[-[s]>ee](https://a.io/b)\n");
    let _bin = stub_openers(&mut p.ed, PRINT_AND_FAIL);
    assert_eq!(follow(&mut p), "t");
    assert_eq!(opener_received(&mut p.ed), "https://a.io/b");
}

#[test]
fn g_o_follows_a_link_by_markdowns_rules() {
    let mut p = on("[-[s]>ee](#part)\n\n# Part\n");
    p.ed.feed_keys([key('g'), key('o')]);
    assert_eq!(state(&p.ed), "[see](#part)\n\n-[#]> Part\n");
}

/// The grammar reads any bracketed text as a reference link.
#[test]
fn a_reference_asks_the_language_server_whatever_it_names() {
    for marked in [
        "[[-[t]>odo]]\n",
        "[a-[/]>b]\n",
        "[no-[t]>es][1]\n",
        "[https://a.io/-[b]>]\n",
        "[./-[a]>.md]\n",
    ] {
        let mut p = on(marked);
        stub_server(&mut p);
        assert_eq!(follow(&mut p), "t", "{marked:?}");
        assert_eq!(state(&p.ed), format!("?{marked}"), "{marked:?}");
    }
}

#[test]
fn with_no_server_to_ask_a_reference_is_read_as_in_any_buffer() {
    let mut p = on("see [https://a.io/-[b]>] now\n");
    let _bin = stub_openers(&mut p.ed, PRINT_AND_FAIL);
    assert_eq!(follow(&mut p), "t");
    assert_eq!(opener_received(&mut p.ed), "https://a.io/b");

    let mut p = on("see [[./notes/b-[.]>md]] now\n");
    std::fs::write(p.tmp.path().join("notes/b.md"), "# B\n").unwrap();
    assert_eq!(follow(&mut p), "t");
    assert_eq!(state(&p.ed), "-[#]> B\n");

    let mut p = on("see [a-[/]>b]\n");
    let raised = follow(&mut p);
    assert!(raised.contains("no file a/b"), "{raised}");
}

#[test]
fn a_bare_web_address_or_path_is_followed_off_a_link() {
    let mut p = on("see https://a.io/-[b]>.\n");
    let _bin = stub_openers(&mut p.ed, PRINT_AND_FAIL);
    assert_eq!(follow(&mut p), "t");
    assert_eq!(opener_received(&mut p.ed), "https://a.io/b");

    let mut p = on("run `./-[a]>.md:1`\n");
    assert_eq!(follow(&mut p), "t");
    assert_eq!(state(&p.ed), "-[r]>un `./a.md:1`\n");
}

#[test]
fn a_path_in_prose_completes_as_in_any_buffer() {
    let mut p = on("see notes-[\n]>");
    p.ed.feed_key(key('i'));
    p.ed.feed_key(key('/'));
    p.ed.settle();
    assert_eq!(menu_labels(&p.ed), ["my todo.md", "sub/"]);
    p.ed.feed_key(key_enter());
    assert_eq!(text(&p.ed), "see notes/my todo.md\n");
}

/// A link reads such a path from the root of the repository.
#[test]
fn a_path_from_the_root_of_the_filesystem_lists_its_folder_only_off_a_link() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("x.md"), "").unwrap();
    let folder = folder.path().display();
    for (marked, listed) in [
        (format!("see {folder}-[\n]>"), vec!["x.md"]),
        (format!("[see]({folder}-[\n]>"), vec![]),
    ] {
        let mut p = on(&marked);
        p.ed.feed_key(key('i'));
        p.ed.feed_key(key('/'));
        p.ed.settle();
        assert_eq!(menu_labels(&p.ed), listed, "{marked:?}");
    }
}

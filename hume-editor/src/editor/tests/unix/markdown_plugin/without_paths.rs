//! The plugin without `core:paths`: everything works but following a link to
//! a file or a web address, and completing a link's path.

use super::*;

/// The plugin's editor without `core:paths` on `a.md` holding `marked`,
/// selected as it marks, with `b.md` beside it.
fn alone(marked: &str) -> Preview {
    let mut p = preview_loading("(load-plugin! \"core:markdown\")", Grammars::Both);
    std::fs::write(p.tmp.path().join("b.md"), "# B\n").unwrap();
    p.open_marked("a.md", marked);
    p
}

fn follow(p: &mut Preview) -> String {
    call_result(&mut p.ed, p.tmp.path(), "markdown/follow-link")
}

#[test]
fn the_preview_renders_and_nothing_is_reported() {
    let mut p = alone("# a\n-[\n]>");
    let bid = p.ed.focused_buffer_id();
    p.render();
    assert_eq!(
        p.conceals(bid),
        [replaced(0, 1, "⠈▌", Some("markup.heading.1.marker"))]
    );
    assert_eq!(warnings(&p), Vec::<String>::new());
}

#[test]
fn a_pasted_url_or_path_still_makes_a_link() {
    for pasted in ["https://bar.baz", "b.md"] {
        let mut p = alone("see -[foo]> here\n");
        seed_ring(&mut p.ed, &[pasted]);
        p.ed.feed_key(key('p'));
        assert_eq!(text(&p.ed), format!("see [foo]({pasted}) here\n"));
    }
}

#[test]
fn a_link_to_a_file_or_a_web_address_raises_naming_the_plugin_it_needs() {
    for marked in [
        "[-[s]>ee](b.md)\n",
        "[-[s]>ee](https://a.io)\n",
        "<-[m]>e@a.io>\n",
        "![-[s]>ee](b.png)\n",
    ] {
        let mut p = alone(marked);
        let raised = follow(&mut p);
        assert!(
            raised.contains("(load-plugin! \"core:paths\")"),
            "{marked:?}: {raised}"
        );
        assert_eq!(state(&p.ed), marked);
    }
}

#[test]
fn a_link_to_a_heading_of_the_same_file_still_moves_to_it() {
    let mut p = alone("[-[s]>ee](#part)\n\n# Part\n");
    assert_eq!(follow(&mut p), "t");
    assert_eq!(state(&p.ed), "[see](#part)\n\n-[#]> Part\n");
}

#[test]
fn g_o_follows_a_link_or_names_the_plugin_it_needs() {
    let mut p = alone("[-[s]>ee](#part)\n\n# Part\n");
    p.ed.feed_keys([key('g'), key('o')]);
    assert_eq!(state(&p.ed), "[see](#part)\n\n-[#]> Part\n");

    let mut p = alone("[-[s]>ee](b.md)\n");
    p.ed.feed_keys([key('g'), key('o')]);
    p.ed.settle();
    assert!(
        status(&p.ed).contains("(load-plugin! \"core:paths\")"),
        "{}",
        status(&p.ed)
    );
}

#[test]
fn off_a_link_following_returns_false_and_does_nothing() {
    let mut p = alone("se-[e]> [b](b.md)\n");
    assert_eq!(follow(&mut p), "f");
    assert_eq!(state(&p.ed), "se-[e]> [b](b.md)\n");
}

#[test]
fn a_reference_link_does_nothing_without_a_language_server() {
    let mut p = alone("see [-[b]>.md]\n");
    assert_eq!(follow(&mut p), "f");
    assert_eq!(state(&p.ed), "see [-[b]>.md]\n");
}

#[test]
fn a_links_path_does_not_complete() {
    let mut p = alone("[x]-[\n]>");
    p.ed.feed_key(key('i'));
    p.ed.feed_key(key('('));
    p.ed.settle();
    assert!(p.ed.state.input.buffer_completion().is_none());
    assert_eq!(error_log(&p.ed), Vec::<String>::new());
}

//! Following the link or path under the cursor, in every buffer.

use super::*;

/// The project's editor on `docs/a.txt` holding `marked`, selected as it
/// marks.
fn on(marked: &str) -> Project {
    let mut p = project();
    p.open("docs/a.txt", marked);
    p
}

/// What `paths/follow-link` returned in `p`: see [`call_result`].
fn follow(p: &mut Project) -> String {
    call_result(&mut p.ed, p.tmp.path(), "paths/follow-link")
}

/// The file the focused buffer shows, relative to the project.
fn shown(p: &Project) -> String {
    let path = p.ed.doc().path().expect("the buffer has a file");
    path.strip_prefix(&p.root).unwrap().display().to_string()
}

/// What `paths/follow-link` handed the system's opener from `marked`.
fn opened(marked: &str) -> String {
    let mut p = on(marked);
    let _bin = stub_openers(&mut p.ed, PRINT_AND_FAIL);
    assert_eq!(follow(&mut p), "t", "{marked:?}");
    opener_received(&mut p.ed)
}

/// `line` with the cursor on each character of its first `part` in turn.
fn cursors_over(line: &str, part: &str) -> Vec<String> {
    let start = line.find(part).expect("the line holds the part");
    part.char_indices()
        .map(|(at, _)| marked_at(&format!("{line}\n"), start + at))
        .collect()
}

#[test]
fn a_relative_path_opens_its_file_from_anywhere_in_it() {
    for marked in cursors_over("see notes/todo.txt, then", "notes/todo.txt") {
        let mut p = on(&marked);
        assert_eq!(follow(&mut p), "t", "{marked:?}");
        assert_eq!(shown(&p), "docs/notes/todo.txt", "{marked:?}");
        assert_eq!(state(&p.ed), "-[t]>odo\n");
    }
}

/// `w` and `b` select words, so a part of a path is often selected.
#[test]
fn a_selected_part_of_a_path_opens_the_whole_path() {
    for (marked, file) in [
        ("see -[notes]>/todo.txt\n", "docs/notes/todo.txt"),
        ("see notes/-[todo]>.txt\n", "docs/notes/todo.txt"),
        ("see ../docs/../-[src]>/lib.rs\n", "src/lib.rs"),
        ("see ../src/-[Makefile]>\n", "src/Makefile"),
        ("see ../src/-[Makefile ]>now\n", "src/Makefile"),
        ("see-[ ../src]>/Makefile\n", "src/Makefile"),
    ] {
        let mut p = on(marked);
        p.write(&["Makefile", "src/Makefile"]);
        assert_eq!(follow(&mut p), "t", "{marked:?}");
        assert_eq!(shown(&p), file, "{marked:?}");
    }

    let mut p = on("at -[main.rs]>:2:5\n");
    assert_eq!(follow(&mut p), "t");
    assert_eq!(state(&p.ed), "fn main() {}\nlet -[x]>;\nend\n");

    assert_eq!(
        opened("see https://a.io/-[docs]>/b\n"),
        "https://a.io/docs/b"
    );
}

/// The selection says where the path is, and what is followed is the whole
/// path, missing or not.
#[test]
fn a_selected_part_that_names_a_file_does_not_stand_for_a_missing_path() {
    let mut p = on("--- a/-[src/lib.rs]>\n");
    let raised = follow(&mut p);
    assert!(raised.contains("no file a/src/lib.rs"), "{raised}");
    assert_eq!(shown(&p), "docs/a.txt");
}

#[test]
fn a_file_not_yet_written_is_followed_through_a_symlinked_folder() {
    // The folder the file is opened from, and the path that names it.
    for (opened_from, path) in [("link", "./new.rs"), ("docs", "LINK/new.rs")] {
        let mut p = project();
        let (docs, link) = (p.root.join("docs"), p.root.join("link"));
        std::os::unix::fs::symlink(&docs, &link).unwrap();
        let new = p.root.join(opened_from).join("new.rs");
        p.ed.execute_typed("e", Some(new.to_str().unwrap()))
            .unwrap();
        let bid = p.ed.focused_buffer_id();
        let line = path.replace("LINK", link.to_str().unwrap());
        p.open("docs/a.txt", &cursors_over(&line, &line)[0]);
        assert_eq!(follow(&mut p), "t", "{path}");
        assert_eq!(p.ed.focused_buffer_id(), bid, "{path}");
    }
}

#[test]
fn a_file_not_yet_written_is_followed_in_a_folder_not_yet_made() {
    let mut p = project();
    let new = p.root.join("new/draft.txt");
    p.ed.execute_typed("e", Some(new.to_str().unwrap()))
        .unwrap();
    let bid = p.ed.focused_buffer_id();
    p.open("docs/a.txt", "see ../new/-[d]>raft.txt\n");
    assert_eq!(follow(&mut p), "t");
    assert_eq!(p.ed.focused_buffer_id(), bid);
}

#[test]
fn a_file_not_yet_written_is_shown_by_its_path() {
    for path in ["new.rs", "./new.rs", "../docs/new.rs", "../docs/new.rs:1"] {
        let mut p = project();
        let new = p.root.join("docs/new.rs");
        p.ed.execute_typed("e", Some(new.to_str().unwrap()))
            .unwrap();
        p.ed.feed_keys([key('i'), key('x'), key_esc()]);
        let bid = p.ed.focused_buffer_id();
        p.open("docs/a.txt", &marked_at_start(&format!("{path}\n")));
        assert_eq!(follow(&mut p), "t", "{path}");
        assert_eq!(p.ed.focused_buffer_id(), bid, "{path}");
        assert_eq!(text(&p.ed), "x\n", "{path}");
    }
}

#[test]
fn a_path_ends_at_a_typographic_quote_or_bracket() {
    for around in ["“@”", "„@“", "‘@’", "«@»", "「@」", "（@）"] {
        let line = around.replace('@', "notes/todo.txt");
        let first = cursors_over(&line, "notes/todo.txt");
        for marked in [&first[0], &first[first.len() - 1]] {
            let mut p = on(marked);
            assert_eq!(follow(&mut p), "t", "{marked:?}");
            assert_eq!(shown(&p), "docs/notes/todo.txt", "{marked:?}");
        }
    }
}

#[test]
fn a_path_from_the_home_folder_opens_its_file() {
    let mut p = project();
    let path = p.home_path("main.rs");
    p.open("docs/a.txt", &marked_at_start(&format!("{path}\n")));
    assert_eq!(follow(&mut p), "t");
    assert_eq!(shown(&p), "main.rs");
}

/// `:e` opens an unsaved buffer on each text's path, and following the same
/// text lands on that buffer.
#[test]
fn a_path_names_the_file_the_edit_command_opens() {
    for written in [
        "~/ROOT/main.rs",
        "src/:12",
        "main.rs:99999999999999999999999",
    ] {
        let mut p = project();
        let path = written.replace("ROOT", p.root.to_str().unwrap());
        p.ed.execute_typed("e", Some(&path)).unwrap();
        let bid = p.ed.focused_buffer_id();
        p.open("docs/a.txt", &cursors_over(&path, &path)[0]);
        assert_eq!(follow(&mut p), "t", "{written}");
        assert_eq!(p.ed.focused_buffer_id(), bid, "{written}");
    }
}

#[test]
fn a_path_opens_in_any_buffer() {
    let mut p = project();
    p.open("docs/a.rs", "// notes/-[t]>odo.txt\n");
    assert_eq!(follow(&mut p), "t");
    assert_eq!(shown(&p), "docs/notes/todo.txt");

    let mut p = project();
    p.open_unsaved("src/-[l]>ib.rs\n");
    assert_eq!(follow(&mut p), "t");
    assert_eq!(shown(&p), "src/lib.rs");
}

#[test]
fn a_path_the_files_folder_does_not_hold_is_read_from_the_working_directory() {
    let mut p = on("-[m]>ain.rs\n");
    assert_eq!(follow(&mut p), "t");
    assert_eq!(shown(&p), "main.rs");

    let mut p = on("-[m]>ain.rs\n");
    p.write(&["docs/main.rs"]);
    assert_eq!(follow(&mut p), "t");
    assert_eq!(shown(&p), "docs/main.rs");
}

#[test]
fn an_absolute_path_opens_its_file() {
    let mut p = project();
    let path = p.root.join("main.rs");
    p.open(
        "docs/a.txt",
        &marked_at_start(&format!("{}\n", path.display())),
    );
    assert_eq!(follow(&mut p), "t");
    assert_eq!(shown(&p), "main.rs");
}

#[test]
fn an_image_opens_in_the_system_app() {
    for (marked, image) in [
        ("see img/-[l]>ogo.png\n", "docs/img/logo.png"),
        ("see img/-[P]>HOTO.JPG:3\n", "docs/img/PHOTO.JPG"),
    ] {
        let mut p = on(marked);
        p.write(&[image]);
        let _bin = stub_openers(&mut p.ed, PRINT_AND_FAIL);
        assert_eq!(follow(&mut p), "t", "{marked:?}");
        let image = p.root.join(image);
        assert_eq!(opener_received(&mut p.ed), image.display().to_string());
        assert_eq!(shown(&p), "docs/a.txt");
    }
}

#[test]
fn an_svg_opens_its_source() {
    let mut p = on("see img/-[l]>ogo.svg\n");
    p.write(&["docs/img/logo.svg"]);
    assert_eq!(follow(&mut p), "t");
    assert_eq!(shown(&p), "docs/img/logo.svg");
}

#[test]
fn a_line_and_a_column_place_the_cursor() {
    for (place, landed) in [
        ("main.rs:2", "fn main() {}\n-[l]>et x;\nend\n"),
        ("main.rs:2:5", "fn main() {}\nlet -[x]>;\nend\n"),
        ("main.rs:2:99", "fn main() {}\nlet x-[;]>\nend\n"),
        ("main.rs:99", "fn main() {}\nlet x;\n-[e]>nd\n"),
    ] {
        for marked in cursors_over(&format!("at {place}: error"), place) {
            let mut p = on(&marked);
            assert_eq!(follow(&mut p), "t", "{marked:?}");
            assert_eq!(state(&p.ed), landed, "{marked:?}");
        }
    }
}

#[test]
fn a_column_counts_characters_as_they_are_seen() {
    let mut p = on("u.t-[x]>t:1:3\n");
    std::fs::write(p.root.join("docs/u.txt"), "e\u{301}e\u{301}x\n").unwrap();
    assert_eq!(follow(&mut p), "t");
    assert_eq!(state(&p.ed), "e\u{301}e\u{301}-[x]>\n");
}

#[test]
fn a_line_or_column_of_zero_raises() {
    for place in ["main.rs:0", "main.rs:2:0"] {
        let mut p = on(&marked_at_start(&format!("{place}\n")));
        let raised = follow(&mut p);
        assert!(raised.contains("start at 1"), "{place}: {raised}");
        assert_eq!(shown(&p), "docs/a.txt");
    }
}

#[test]
fn a_file_named_with_a_colon_and_a_number_wins_over_a_line() {
    let mut p = on("mai-[n]>.rs:2\n");
    std::fs::write(p.root.join("main.rs:2"), "literal\n").unwrap();
    assert_eq!(follow(&mut p), "t");
    assert_eq!(state(&p.ed), "-[l]>iteral\n");
}

#[test]
fn a_full_stop_after_a_path_is_not_part_of_it() {
    let mut p = on("See notes/to-[d]>o.txt.\n");
    assert_eq!(follow(&mut p), "t");
    assert_eq!(shown(&p), "docs/notes/todo.txt");
}

#[test]
fn a_path_to_a_missing_file_raises() {
    for path in ["notes/gone.txt", "gone/todo.txt", "gone/../notes/todo.txt"] {
        let mut p = on(&cursors_over(&format!("see {path}"), path)[0]);
        let raised = follow(&mut p);
        assert!(raised.contains(&format!("no file {path}")), "{raised}");
        assert_eq!(shown(&p), "docs/a.txt");
    }
}

/// Reading a device can block for good.
#[test]
fn a_path_to_a_device_raises() {
    let mut p = on("dd if=-[/]>dev/null\n");
    let raised = follow(&mut p);
    assert!(raised.contains("no file /dev/null"), "{raised}");
    assert_eq!(shown(&p), "docs/a.txt");
}

/// On Windows such a path names a host, which only looking for the file
/// would sign the user in to.
#[test]
fn a_path_that_starts_with_two_slashes_is_not_looked_up() {
    for (marked, file) in [
        ("-[/]>/ROOT/main.rs\n", "main.rs"),
        ("-[~]>///ROOT/main.rs\n", "main.rs"),
        ("-[\\\\host]>\n", "docs/\\\\host"),
    ] {
        let mut p = project();
        p.write(&[file]);
        let path = p.root.display().to_string();
        p.open("docs/a.txt", &marked.replace("/ROOT", &path));
        assert_eq!(follow(&mut p), "f", "{marked:?}");
        assert_eq!(shown(&p), "docs/a.txt", "{marked:?}");
    }
}

#[test]
fn a_path_to_a_folder_raises() {
    let mut p = on("see ../-[s]>rc\n");
    let raised = follow(&mut p);
    assert!(raised.contains("is a folder"), "{raised}");
}

#[test]
fn text_that_is_no_link_returns_false_and_says_so() {
    for marked in [
        "-[n]>otes are here\n",
        "-[notes ]>are here\n",
        "fn mai-[n]>()\n",
        "a -[ ]> b\n",
        "a -[/]> b\n",
        "-[/]>/ x\n",
        "-[\n]>",
    ] {
        let mut p = on(marked);
        assert_eq!(follow(&mut p), "f", "{marked:?}");
        assert_eq!(state(&p.ed), marked);
        call(&mut p.ed, "paths/follow-link");
        assert!(
            status(&p.ed).contains("no link or path under the cursor"),
            "{marked:?}: {}",
            status(&p.ed)
        );
    }
}

#[test]
fn a_selected_path_with_a_space_opens_its_file() {
    for marked in ["open -[my notes.txt]> now\n", "open -[my notes.txt ]>now\n"] {
        let mut p = on(marked);
        p.write(&["docs/my notes.txt"]);
        assert_eq!(follow(&mut p), "t", "{marked:?}");
        assert_eq!(shown(&p), "docs/my notes.txt", "{marked:?}");
    }
}

#[test]
fn a_selected_place_with_a_space_in_its_path_lands_on_it() {
    let mut p = on("open -[my notes.txt:2]> now\n");
    std::fs::write(p.root.join("docs/my notes.txt"), "one\ntwo\n").unwrap();
    assert_eq!(follow(&mut p), "t");
    assert_eq!(state(&p.ed), "one\n-[t]>wo\n");
}

#[test]
fn a_selection_that_names_no_file_leaves_the_link_under_the_cursor() {
    let mut p = on("-[see notes/todo.txt]>\n");
    assert_eq!(follow(&mut p), "t");
    assert_eq!(shown(&p), "docs/notes/todo.txt");
}

#[test]
fn a_web_address_opens_without_what_surrounds_it() {
    const URL: &str = "https://x.io/a_(b)?q=1#c";
    for around in [
        "see @ now",
        "(@)",
        "[t](@)",
        "[@]",
        "<@>",
        "\"@\",",
        "'@')",
        "@.",
        "(see @).",
        "**@**",
        "@, and",
        "`@`",
        "url=@",
        "“@”",
        "«@»",
        "「@」",
    ] {
        let line = around.replace('@', URL);
        let first = cursors_over(&line, URL);
        for marked in [&first[0], &first[first.len() - 1]] {
            assert_eq!(opened(marked), URL, "{marked:?}");
        }
    }
}

#[test]
fn a_web_address_opens_from_anywhere_in_it() {
    const URL: &str = "https://a.io/b";
    for marked in cursors_over(&format!("// see {URL}."), URL) {
        assert_eq!(opened(&marked), URL, "{marked:?}");
    }
}

#[test]
fn a_web_address_inside_another_opens_the_whole() {
    const URL: &str = "https://archive.org/web/https://a.io/b";
    for marked in cursors_over(URL, URL) {
        assert_eq!(opened(&marked), URL, "{marked:?}");
    }
}

#[test]
fn each_of_two_web_addresses_with_no_space_between_opens_itself() {
    let line = "[a](https://a.io)[b](https://b.io)";
    assert_eq!(
        opened(&cursors_over(line, "https://a.io")[9]),
        "https://a.io"
    );
    assert_eq!(
        opened(&cursors_over(line, "https://b.io")[9]),
        "https://b.io"
    );
}

#[test]
fn a_selected_web_address_opens() {
    assert_eq!(opened("see -[https://a.io/b,c ]>\n"), "https://a.io/b,c");
}

#[test]
fn a_mail_address_with_its_scheme_opens() {
    assert_eq!(opened("write to mailto:-[a]>@b.c.\n"), "mailto:a@b.c");
}

#[test]
fn a_scheme_in_capitals_opens() {
    assert_eq!(opened("-[H]>TTPS://a.io\n"), "HTTPS://a.io");
    // A selected URL opens as it is, its last comma included.
    assert_eq!(opened("-[HTTPS://a.io/b,]>\n"), "HTTPS://a.io/b,");
}

/// One letter and a `:` is a Windows drive, and a project can hold a folder
/// of that name.
#[test]
fn a_drive_letter_is_no_scheme() {
    let mut p = on("-[c]>://run.command\n");
    p.write(&["c:/run.command"]);
    let _bin = stub_openers(&mut p.ed, PRINT_AND_FAIL);
    assert_eq!(follow(&mut p), "f");
    assert!(p.ed.state.config.async_jobs.is_empty());
    assert_eq!(state(&p.ed), "-[c]>://run.command\n");
}

#[test]
fn a_url_with_another_scheme_raises() {
    for (marked, scheme) in [
        ("-[f]>ile:///tmp/x.exe\n", "file:"),
        ("see ft-[p]>://example.com/a\n", "ftp:"),
        ("-[file:///tmp/x]>\n", "file:"),
    ] {
        let mut p = on(marked);
        let raised = follow(&mut p);
        assert!(
            raised.contains("opens only http, https and mailto links")
                && raised.contains(&format!("not {scheme}")),
            "{marked:?}: {raised}"
        );
    }
}

#[test]
fn in_an_untrusted_folder_a_path_opens_and_a_web_address_reaches_no_program() {
    let mut p = on("see https://exa-[m]>ple.com/a\n");
    p.ed.state.trust = crate::editor::trust::FolderTrust::default();
    assert_opener_refused(&mut p.ed, |ed| call(ed, "paths/follow-link"));

    let mut p = on("see notes/-[t]>odo.txt\n");
    p.ed.state.trust = crate::editor::trust::FolderTrust::default();
    assert_eq!(follow(&mut p), "t");
    assert_eq!(shown(&p), "docs/notes/todo.txt");
}

#[test]
fn a_place_lands_on_a_cursor_in_extend_mode_too() {
    let mut p = on("see main.rs-[:]>2:5\n");
    p.ed.feed_keys([key('e'), key('g'), key('o')]);
    assert_eq!(state(&p.ed), "fn main() {}\nlet -[x]>;\nend\n");
}

#[test]
fn g_o_follows_the_path_under_the_cursor() {
    let mut p = on("see notes/-[t]>odo.txt\n");
    p.ed.feed_keys([key('g'), key('o')]);
    assert_eq!(shown(&p), "docs/notes/todo.txt");
}

#[test]
fn following_a_path_records_one_jump_back() {
    let mut p = on("see main.rs-[:]>2:5\n");
    assert_eq!(follow(&mut p), "t");
    call(&mut p.ed, "jump-backward");
    assert_eq!(shown(&p), "docs/a.txt");
}

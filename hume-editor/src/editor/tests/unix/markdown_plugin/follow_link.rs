//! Following the link under the cursor in a Markdown buffer.

use super::*;

/// The plugin's editor on `a.md` holding `marked`, selected as it marks,
/// with each of `files` written as `(name, text)` beside it.
fn linking(marked: &str, files: &[(&str, &str)]) -> Preview {
    let mut p = preview();
    for (name, text) in files {
        std::fs::write(p.tmp.path().join(name), text).unwrap();
    }
    p.open_marked("a.md", marked);
    p
}

/// The state of `b.md`, holding `b`, once `[see](b.md#{fragment})` is
/// followed into it and it parses.
fn landed(fragment: &str, b: &str) -> String {
    let mut p = linking(&format!("[-[s]>ee](b.md#{fragment})\n"), &[("b.md", b)]);
    assert_eq!(follow(&mut p), "t", "{b:?}");
    p.parse();
    state(&p.ed)
}

/// What `markdown/follow-link` returned in `p`: see [`call_result`].
fn follow(p: &mut Preview) -> String {
    call_result(&mut p.ed, p.tmp.path(), "markdown/follow-link")
}

/// What `markdown/follow-link` handed the system's opener in `p`.
fn opened(p: &mut Preview) -> String {
    let _bin = stub_openers(&mut p.ed, PRINT_AND_FAIL);
    assert_eq!(follow(p), "t");
    opener_received(&mut p.ed)
}

#[test]
fn a_link_to_a_markdown_file_opens_it() {
    let mut p = linking("see [-[b]>](b.md)\n", &[("b.md", "# B\n")]);
    assert_eq!(follow(&mut p), "t");
    assert_eq!(state(&p.ed), "-[#]> B\n");
}

#[test]
fn a_link_to_a_heading_moves_to_it() {
    let mut p = linking(
        "[-[s]>ee](#second-part)\n\n# First\n\n## Second part\n",
        &[],
    );
    assert_eq!(follow(&mut p), "t");
    assert_eq!(
        state(&p.ed),
        "[see](#second-part)\n\n# First\n\n-[#]># Second part\n"
    );
}

#[test]
fn a_link_to_a_heading_of_another_file_skips_code_blocks() {
    let b = "# B\n\n```\n## Part two\n```\n\n## Part two ##\n";
    assert_eq!(
        landed("part-two", b),
        b.replacen("## Part two ##", "-[#]># Part two ##", 1)
    );
}

#[test]
fn a_link_to_an_underlined_heading_moves_to_it() {
    let b = "Intro\n\nPart Two\n--------\n";
    assert_eq!(landed("part-two", b), "Intro\n\n-[P]>art Two\n--------\n");
}

#[test]
fn a_link_to_a_missing_heading_opens_the_file_at_its_start() {
    let mut p = linking("[-[s]>ee](b.md#nowhere)\n", &[("b.md", "# B\n")]);
    assert_eq!(follow(&mut p), "t");
    p.parse();
    assert_eq!(state(&p.ed), "-[#]> B\n");
    assert!(
        warning_log(&p.ed)
            .iter()
            .any(|w| w.contains("no heading #nowhere")),
        "{:?}",
        warning_log(&p.ed)
    );
}

#[test]
fn a_fence_closes_only_on_a_run_as_long_as_its_opener() {
    let b = "# B\n\n````\n```rust\n## Install\n```\n````\n\n## Install\n";
    assert_eq!(
        landed("install", b),
        "# B\n\n````\n```rust\n## Install\n```\n````\n\n-[#]># Install\n"
    );
}

#[test]
fn front_matter_holds_no_heading() {
    let b = "---\ntitle: Intro\n---\n\n## Title: Intro\n";
    assert_eq!(
        landed("title-intro", b),
        "---\ntitle: Intro\n---\n\n-[#]># Title: Intro\n"
    );
}

#[test]
fn a_heading_in_a_quote_or_a_list_item_is_found() {
    for (b, shown) in [
        ("# B\n\n> ## Setup\n", "# B\n\n> -[#]># Setup\n"),
        ("# B\n\n- ## Setup\n", "# B\n\n- -[#]># Setup\n"),
    ] {
        assert_eq!(landed("setup", b), shown, "{b:?}");
    }
}

#[test]
fn a_heading_is_named_by_the_text_the_preview_shows() {
    for (b, fragment, shown) in [
        (
            "# B\n\n## [API](api.md)\n",
            "api",
            "# B\n\n-[#]># [API](api.md)\n",
        ),
        (
            "# B\n\n## [1.2](https://x.io/v1.2) - Q&amp;A\n",
            "12---qa",
            "# B\n\n-[#]># [1.2](https://x.io/v1.2) - Q&amp;A\n",
        ),
    ] {
        assert_eq!(landed(fragment, b), shown, "{b:?}");
    }
}

#[test]
fn a_repeated_heading_is_named_with_its_count() {
    let b = "## Setup\n\nx\n\n## Setup\n\ny\n\n## Setup\n";
    assert_eq!(
        landed("setup-2", b),
        "## Setup\n\nx\n\n## Setup\n\ny\n\n-[#]># Setup\n"
    );
}

#[test]
fn a_bare_hash_moves_to_the_start_with_no_warning() {
    let mut p = linking("# A\n\n[-[t]>op](#)\n", &[]);
    assert_eq!(follow(&mut p), "t");
    assert_eq!(state(&p.ed), "-[#]> A\n\n[top](#)\n");
    assert_eq!(warning_log(&p.ed), Vec::<String>::new());
}

#[test]
fn a_move_before_the_file_is_parsed_keeps_the_cursor() {
    let b = "# B\nmore\n\n## Part two\n";
    let mut p = linking("[-[s]>ee](b.md#part-two)\n", &[("b.md", b)]);
    assert_eq!(follow(&mut p), "t");
    call(&mut p.ed, "move-down");
    p.parse();
    assert_eq!(state(&p.ed), "# B\n-[m]>ore\n\n## Part two\n");
}

#[test]
fn a_fragment_into_a_file_that_is_not_markdown_opens_it_at_its_start() {
    let mut p = linking("[-[n]>otes](n.txt#a)\n", &[("n.txt", "x\n# A\n")]);
    assert_eq!(follow(&mut p), "t");
    p.wait();
    assert_eq!(state(&p.ed), "-[x]>\n# A\n");
}

/// Draws frames until the focused buffer's tree matches its text, with the
/// held clock standing still.
fn parse_now(p: &mut Preview) {
    let bid = p.ed.focused_buffer_id();
    let (width, height) = p.size;
    poll_until(
        &mut p.ed,
        |ed| {
            frame(ed, width, height);
            ed.settle();
        },
        |ed| ed.state.buffers.get(bid).current_layers().is_some(),
    );
    // Installing the tree queues OnSyntaxChanged, which the next settle drains.
    // Callers assert on what that hook does, so wait for it here.
    p.ed.settle();
}

/// Moves `p`'s held clock on by `ms` and settles.
fn advance(p: &mut Preview, ms: u64) {
    p.ed.state.clock.advance(Duration::from_millis(ms));
    p.ed.settle();
}

/// The warnings in `p`'s log that say no heading matches `#fragment`.
fn missed(p: &Preview, fragment: &str) -> usize {
    let warning = format!("markdown: no heading #{fragment}");
    warning_log(&p.ed)
        .iter()
        .filter(|w| w.contains(&warning))
        .count()
}

#[test]
fn a_file_that_is_not_markdown_warns_after_a_second() {
    let mut p = linking("[-[n]>otes](n.txt#a)\n", &[("n.txt", "x\n# A\n")]);
    assert_eq!(follow(&mut p), "t");
    advance(&mut p, 900);
    assert_eq!(missed(&p, "a"), 0);
    advance(&mut p, 100);
    assert_eq!(missed(&p, "a"), 1);
    assert_eq!(state(&p.ed), "-[x]>\n# A\n");
}

#[test]
fn a_missing_heading_of_the_parsed_buffer_warns_at_once() {
    let mut p = linking("[-[s]>ee](#nowhere)\n\n# A\n", &[]);
    p.parse();
    assert_eq!(follow(&mut p), "t");
    assert_eq!(missed(&p, "nowhere"), 1);
}

#[test]
fn a_missing_heading_of_an_open_parsed_file_warns_at_once() {
    let mut p = linking("[-[s]>ee](b.md#nowhere)\n", &[("b.md", "# B\n")]);
    assert_eq!(follow(&mut p), "t");
    p.parse();
    assert_eq!(missed(&p, "nowhere"), 1);
    call(&mut p.ed, "buffer-goto-alternate");
    call(&mut p.ed, "markdown/follow-link");
    assert_eq!(missed(&p, "nowhere"), 2);
}

#[test]
fn an_image_naming_a_heading_moves_to_it() {
    let mut p = linking("![-[x]>](#a)\n\n# A\n", &[]);
    assert_eq!(follow(&mut p), "t");
    assert_eq!(state(&p.ed), "![x](#a)\n\n-[#]> A\n");
}

#[test]
fn a_fragment_into_an_open_file_in_another_language_warns_at_once() {
    let mut p = preview();
    p.ed.state
        .config
        .languages
        .register_identity("toml", &["toml"], &[], &[])
        .unwrap();
    p.open("c.toml", "x = 1\n");
    p.open_marked("a.md", "[-[c]>onf](c.toml#a)\n");
    assert_eq!(follow(&mut p), "t");
    assert_eq!(missed(&p, "a"), 1);
    assert_eq!(state(&p.ed), "-[x]> = 1\n");
}

#[test]
fn an_edit_before_the_file_is_parsed_keeps_the_cursor() {
    let b = "# B\n\n## Part two\n";
    let mut p = linking("[-[s]>ee](b.md#part-two)\n", &[("b.md", b)]);
    run(
        &mut p.ed,
        p.tmp.path(),
        r#"(define-command! "append-x" "" (lambda (pane) (edit-text! pane (list (hashmap (make-default-comparator) 'start-char 17 'end-char 17 'text "x")))))"#,
    );
    assert_eq!(follow(&mut p), "t");
    call(&mut p.ed, "append-x");
    p.parse();
    assert_eq!(state(&p.ed), "-[#]> B\n\n## Part two\nx\n");
}

#[test]
fn leaving_the_file_before_it_parses_stays_on_the_other_buffer() {
    let b = "# B\n\n## Part two\n";
    let mut p = linking("[-[s]>ee](b.md#part-two)\n", &[("b.md", b)]);
    assert_eq!(follow(&mut p), "t");
    let target = p.ed.focused_buffer_id();
    call(&mut p.ed, "buffer-goto-alternate");
    let (width, height) = p.size;
    poll_until(
        &mut p.ed,
        |ed| {
            frame(ed, width, height);
            ed.settle();
        },
        |ed| ed.state.buffers.get(target).current_layers().is_some(),
    );
    assert_eq!(state(&p.ed), "[-[s]>ee](b.md#part-two)\n");
}

#[test]
fn the_heading_move_records_a_jump_back_to_the_files_start() {
    let b = "# B\n\n## Part two\n";
    let mut p = linking("[-[s]>ee](b.md#part-two)\n", &[("b.md", b)]);
    assert_eq!(follow(&mut p), "t");
    p.parse();
    assert_eq!(state(&p.ed), "# B\n\n-[#]># Part two\n");
    call(&mut p.ed, "jump-backward");
    assert_eq!(state(&p.ed), "-[#]> B\n\n## Part two\n");
}

#[test]
fn a_heading_found_after_the_warning_still_moves_to_it() {
    let mut p = linking("[-[n]>otes](n.txt#a)\n", &[("n.txt", "x\n# A\n")]);
    assert_eq!(follow(&mut p), "t");
    advance(&mut p, 1000);
    assert_eq!(missed(&p, "a"), 1);
    run(
        &mut p.ed,
        p.tmp.path(),
        r#"(define-command! "to-markdown" "" (lambda (pane) (set-buffer-option! pane 'language "markdown")))"#,
    );
    call(&mut p.ed, "to-markdown");
    parse_now(&mut p);
    assert_eq!(state(&p.ed), "x\n-[#]> A\n");
}

#[test]
fn a_heading_found_by_the_parse_logs_no_warning() {
    let b = "# B\n\n## Part two\n";
    let mut p = linking("[-[s]>ee](b.md#part-two)\n", &[("b.md", b)]);
    assert_eq!(follow(&mut p), "t");
    parse_now(&mut p);
    advance(&mut p, 2000);
    assert_eq!(state(&p.ed), "# B\n\n-[#]># Part two\n");
    assert_eq!(warning_log(&p.ed), Vec::<String>::new());
}

#[test]
fn the_next_follow_drops_the_wait_and_its_warning() {
    let mut p = linking("[-[n]>otes](n.txt#a)\n", &[("n.txt", "x\n# A\n")]);
    assert_eq!(follow(&mut p), "t");
    call(&mut p.ed, "buffer-goto-alternate");
    assert_eq!(state(&p.ed), "[-[n]>otes](n.txt#a)\n");
    call(&mut p.ed, "markdown/follow-link");
    assert_eq!(state(&p.ed), "-[x]>\n# A\n");
    advance(&mut p, 2000);
    assert_eq!(missed(&p, "a"), 1);
}

#[test]
fn a_percent_encoded_path_names_the_decoded_file() {
    let mut p = linking(
        "[-[n]>otes](my%20notes.md)\n",
        &[("my notes.md", "hello\n")],
    );
    assert_eq!(follow(&mut p), "t");
    assert_eq!(state(&p.ed), "-[h]>ello\n");
}

#[test]
fn an_encoded_hash_in_a_path_names_a_file_with_a_hash() {
    let mut p = linking("[-[n]>otes](a%23b.md)\n", &[("a#b.md", "hello\n")]);
    assert_eq!(follow(&mut p), "t");
    assert_eq!(state(&p.ed), "-[h]>ello\n");
}

#[test]
fn a_percent_escape_that_is_not_utf_8_raises() {
    let mut p = linking("[-[x]>](%FF.md)\n", &[]);
    let raised = follow(&mut p);
    assert!(
        raised.contains("%FF.md is not valid percent-encoded UTF-8"),
        "{raised}"
    );
}

#[test]
fn a_percent_encoded_fragment_names_the_decoded_heading() {
    let mut p = linking("[-[c]>](#caf%C3%A9)\n\n## Café\n", &[]);
    assert_eq!(follow(&mut p), "t");
    assert_eq!(state(&p.ed), "[c](#caf%C3%A9)\n\n-[#]># Café\n");
}

#[test]
fn a_backslash_escape_in_a_path_names_the_escaped_character() {
    let mut p = linking(
        "[-[n]>otes](notes\\(1\\).md)\n",
        &[("notes(1).md", "hello\n")],
    );
    assert_eq!(follow(&mut p), "t");
    assert_eq!(state(&p.ed), "-[h]>ello\n");
}

#[test]
fn a_percent_without_two_hex_digits_stays_as_written() {
    let mut p = linking("[-[n]>otes](50%zz.md)\n", &[("50%zz.md", "hello\n")]);
    assert_eq!(follow(&mut p), "t");
    assert_eq!(state(&p.ed), "-[h]>ello\n");
}

#[test]
fn an_escaped_or_referenced_hash_names_a_heading() {
    let b = "# B\n\n## Part two\n";
    for destination in ["b.md\\#part-two", "b.md&#35;part-two"] {
        let mut p = linking(&format!("[-[s]>ee]({destination})\n"), &[("b.md", b)]);
        assert_eq!(follow(&mut p), "t", "{destination}");
        p.parse();
        assert_eq!(state(&p.ed), "# B\n\n-[#]># Part two\n", "{destination}");
    }
}

#[test]
fn an_angle_destination_names_its_file() {
    let mut p = linking(
        "[-[n]>otes](<my notes.md>)\n",
        &[("my notes.md", "hello\n")],
    );
    assert_eq!(follow(&mut p), "t");
    assert_eq!(state(&p.ed), "-[h]>ello\n");
}

#[test]
fn a_link_to_a_folder_raises() {
    let mut p = linking("[-[n]>otes](sub)\n", &[]);
    std::fs::create_dir(p.tmp.path().join("sub")).unwrap();
    assert!(follow(&mut p).contains("is a folder"), "{}", status(&p.ed));
    assert_eq!(state(&p.ed), "[-[n]>otes](sub)\n");
}

/// Reading a device can block for good.
#[test]
fn a_link_to_a_device_raises() {
    let mut p = linking("[-[n]>ull](null)\n", &[]);
    std::os::unix::fs::symlink("/dev/null", p.tmp.path().join("null")).unwrap();
    let raised = follow(&mut p);
    assert!(raised.contains("no file"), "{raised}");
    assert_eq!(state(&p.ed), "[-[n]>ull](null)\n");
}

/// A renderer reads such a destination as a web address, and Windows as a
/// host's file.
#[test]
fn a_link_that_starts_with_two_slashes_raises_and_is_not_looked_up() {
    for slashes in ["//", "%2F/", "%5C%5C"] {
        let mut p = linking("-[x]>\n", &[("n.md", "hello\n"), ("\\\\n.md", "hello\n")]);
        let path = match slashes {
            "%5C%5C" => "n.md".to_string(),
            _ => p.tmp.path().join("n.md").display().to_string()[1..].to_string(),
        };
        let marked = format!("[-[n]>otes]({slashes}{path})\n");
        p.open_marked("b.md", &marked);
        p.parse();
        let raised = follow(&mut p);
        assert!(raised.contains("network path"), "{slashes}: {raised}");
        assert_eq!(state(&p.ed), marked);
    }
}

#[test]
fn a_relative_link_in_a_buffer_with_no_file_raises() {
    let mut p = linking("-[x]>\n", &[("n.md", "hello\n")]);
    p.open_unsaved_marked("[-[n]>otes](n.md)\n");
    p.parse();
    assert!(
        follow(&mut p).contains("a buffer with no file"),
        "{}",
        status(&p.ed)
    );
}

/// The plugin's editor in a folder holding `docs/` and `n.md`, which reads
/// "hello".
fn beside_docs() -> Preview {
    let p = preview();
    std::fs::create_dir(p.tmp.path().join("docs")).unwrap();
    std::fs::write(p.tmp.path().join("n.md"), "hello\n").unwrap();
    p
}

#[test]
fn a_link_that_starts_with_a_slash_is_read_from_the_root_of_the_repository() {
    let mut p = beside_docs();
    make_repository(p.tmp.path());
    p.open_marked("docs/a.md", "[-[n]>otes](/n.md)\n");
    assert_eq!(follow(&mut p), "t");
    assert_eq!(state(&p.ed), "-[h]>ello\n");

    let mut p = beside_docs();
    make_repository(p.tmp.path());
    p.work_in("docs");
    p.open_unsaved_marked("[-[n]>otes](/n.md)\n");
    p.parse();
    assert_eq!(follow(&mut p), "t");
    assert_eq!(state(&p.ed), "-[h]>ello\n");
}

#[test]
fn a_link_that_starts_with_a_slash_outside_a_repository_is_read_from_the_working_directory() {
    let mut p = beside_docs();
    p.work_in("");
    p.open_marked("docs/a.md", "[-[n]>otes](/n.md)\n");
    assert_eq!(follow(&mut p), "t");
    assert_eq!(state(&p.ed), "-[h]>ello\n");
}

#[test]
fn a_link_is_never_read_from_the_root_of_the_filesystem() {
    let mut p = beside_docs();
    make_repository(&p.tmp.path().join("docs"));
    let path = p.tmp.path().join("n.md");
    let marked = format!("[-[n]>otes]({})\n", path.to_str().unwrap());
    p.open_marked("docs/a.md", &marked);
    let raised = follow(&mut p);
    assert!(raised.contains("no file"), "{raised}");
    assert_eq!(state(&p.ed), marked);
}

#[test]
fn a_line_fragment_goes_to_the_line() {
    for (fragment, landed) in [
        ("L2", "one\n-[t]>wo\nthree\n"),
        ("L2-L3", "one\n-[t]>wo\nthree\n"),
        ("L99", "one\ntwo\n-[t]>hree\n"),
    ] {
        let mut p = linking(
            &format!("[-[s]>ee](b.txt#{fragment})\n"),
            &[("b.txt", "one\ntwo\nthree\n")],
        );
        assert_eq!(follow(&mut p), "t", "{fragment}");
        assert_eq!(state(&p.ed), landed, "{fragment}");
    }

    let mut p = linking("[-[s]>ee](#L3)\n\n# Part\n", &[]);
    assert_eq!(follow(&mut p), "t");
    assert_eq!(state(&p.ed), "[see](#L3)\n\n-[#]> Part\n");
}

/// Lines count from 1, and a heading's name is in lowercase.
#[test]
fn a_fragment_that_only_looks_like_a_line_names_a_heading() {
    for (fragment, heading) in [
        ("l1", "L1"),
        ("L0", "L0"),
        ("L1x", "L1x"),
        ("L99999999999999999999999", "L99999999999999999999999"),
    ] {
        assert_eq!(
            landed(fragment, &format!("# B\n\n## {heading}\n")),
            format!("# B\n\n-[#]># {heading}\n"),
            "{fragment}"
        );
    }
}

#[test]
fn a_phone_link_raises_as_a_scheme_that_is_not_opened() {
    let mut p = linking("<tel:-[+]>39123>\n", &[]);
    let raised = follow(&mut p);
    assert!(
        raised.contains("opens only http, https and mailto links, not tel:+39123"),
        "{raised}"
    );
}

#[test]
fn an_entity_in_a_web_address_names_its_character() {
    let mut p = linking("[-[s]>ite](https://a.com/?a=1&amp;b=2)\n", &[]);
    assert_eq!(opened(&mut p), "https://a.com/?a=1&b=2");
}

#[test]
fn a_link_to_a_text_file_opens_it() {
    let mut p = linking("[-[n]>otes](n.txt)\n", &[("n.txt", "hello\n")]);
    assert_eq!(follow(&mut p), "t");
    assert_eq!(state(&p.ed), "-[h]>ello\n");
}

#[test]
fn a_link_to_a_file_not_yet_written_shows_its_buffer() {
    let mut p = preview();
    let new = p.tmp.path().join("new.md");
    p.ed.execute_typed("e", Some(new.to_str().unwrap()))
        .unwrap();
    p.ed.feed_keys([key('i'), key('x'), key_esc()]);
    let bid = p.ed.focused_buffer_id();
    p.open_marked("a.md", "[-[s]>ee](new.md)\n");
    assert_eq!(follow(&mut p), "t");
    assert_eq!(p.ed.focused_buffer_id(), bid);
    assert_eq!(text(&p.ed), "x\n");
}

#[test]
fn a_link_to_a_missing_file_raises() {
    let mut p = linking("[-[g]>one](gone.md)\n", &[]);
    assert!(follow(&mut p).contains("no file"), "{}", status(&p.ed));
    assert_eq!(state(&p.ed), "[-[g]>one](gone.md)\n");
}

#[test]
fn off_a_link_nothing_happens_even_with_a_language_server() {
    for marked in ["[see](b.md) -[t]>ext\n", "a -[[]> [x\n"] {
        let mut p = linking(marked, &[("b.md", "# B\n")]);
        stub_server(&mut p);
        assert_eq!(follow(&mut p), "f", "{marked:?}");
        assert_eq!(state(&p.ed), marked, "{marked:?}");
    }
}

#[test]
fn a_wiki_or_reference_link_asks_the_language_server() {
    for (marked, asked) in [
        ("a [-[T]>ODO] b\n", "?a [-[T]>ODO] b\n"),
        ("see [[-[b]>]]\n", "?see [[-[b]>]]\n"),
        ("see -[[]>[b]]\n", "?see -[[]>[b]]\n"),
        ("see [[b]-[]]>\n", "?see [[b]-[]]>\n"),
        ("see [[b|-[c]>]]\n", "?see [[b|-[c]>]]\n"),
        ("[-[x]>][y]\n\n[y]: b.md\n", "?[-[x]>][y]\n\n[y]: b.md\n"),
        ("[-[x]>][]\n\n[x]: b.md\n", "?[-[x]>][]\n\n[x]: b.md\n"),
        ("see [b-[.]>md]\n", "?see [b-[.]>md]\n"),
        ("see [https://a.io/-[b]>]\n", "?see [https://a.io/-[b]>]\n"),
    ] {
        let mut p = linking(marked, &[("b.md", "# B\n")]);
        stub_server(&mut p);
        assert_eq!(follow(&mut p), "t", "{marked:?}");
        assert_eq!(state(&p.ed), asked, "{marked:?}");
    }
}

#[test]
fn a_reference_link_that_names_nothing_does_nothing_without_a_language_server() {
    for marked in ["see [[-[b]>]]\n", "see [-[a]>/b]\n"] {
        let mut p = linking(marked, &[]);
        assert_eq!(follow(&mut p), "f", "{marked:?}");
        assert_eq!(state(&p.ed), marked, "{marked:?}");
    }
}

/// No server at all, the command to ask one with no server attached, and a
/// server that finds no definitions.
#[test]
fn with_no_server_to_ask_a_web_address_or_file_in_brackets_is_followed() {
    let no_server: [fn(&mut Preview); 3] = [
        |_| {},
        stub_goto_definition,
        |p| {
            attach_server(p, serde_json::json!({ "hoverProvider": true }));
            stub_goto_definition(p);
        },
    ];
    for (case, set_up) in no_server.into_iter().enumerate() {
        for marked in ["see [b-[.]>md]\n", "see [[b-[.]>md]]\n"] {
            let mut p = linking(marked, &[("b.md", "# B\n")]);
            set_up(&mut p);
            assert_eq!(follow(&mut p), "t", "{case}: {marked:?}");
            assert_eq!(state(&p.ed), "-[#]> B\n", "{case}: {marked:?}");
        }
        let mut p = linking("see [https://a.io/-[b]>]\n", &[]);
        set_up(&mut p);
        assert_eq!(opened(&mut p), "https://a.io/b", "{case}");
    }
}

#[test]
fn without_the_inline_grammar_nothing_happens() {
    let mut p = preview_with(None, Grammars::BlockOnly);
    std::fs::write(p.tmp.path().join("b.md"), "# B\n").unwrap();
    p.open_marked("a.md", "see [-[b]>](b.md)\n");
    stub_server(&mut p);
    assert_eq!(follow(&mut p), "f");
    assert_eq!(state(&p.ed), "see [-[b]>](b.md)\n");
}

#[test]
fn a_web_address_opens_in_the_system_app() {
    let mut p = linking("[-[s]>ite](https://example.com/a?q=1&b=2)\n", &[]);
    assert_eq!(opened(&mut p), "https://example.com/a?q=1&b=2");
}

/// A web address is text from the file handed to a program, so in a folder
/// the user has not trusted it reaches none. A link to another file is
/// opened by HUME itself, and still is.
#[test]
fn in_an_untrusted_folder_a_file_link_opens_and_a_web_address_reaches_no_program() {
    let mut p = linking("[-[s]>ite](https://example.com/a)\n", &[]);
    p.ed.state.trust = crate::editor::trust::FolderTrust::default();
    assert_opener_refused(&mut p.ed, |ed| call(ed, "markdown/follow-link"));

    let mut p = linking("see [-[b]>](b.md)\n", &[("b.md", "# B\n")]);
    p.ed.state.trust = crate::editor::trust::FolderTrust::default();
    assert_eq!(follow(&mut p), "t");
    assert_eq!(state(&p.ed), "-[#]> B\n");
}

#[test]
fn an_autolink_opens_without_its_angle_brackets() {
    let mut p = linking("<-[h]>ttps://example.com/a>\n", &[]);
    assert_eq!(opened(&mut p), "https://example.com/a");
}

#[test]
fn a_link_to_an_image_opens_it_in_the_system_app() {
    for marked in [
        "![-[l]>ogo](pic.png)\n",
        "[-[l]>ogo](pic.png)\n",
        "![-[l]>ogo](pic.png#top)\n",
    ] {
        let mut p = linking(marked, &[("pic.png", "")]);
        let opened = opened(&mut p);
        assert!(opened.ends_with("/pic.png"), "{marked:?}: {opened}");
        assert_eq!(state(&p.ed), marked);
    }
}

#[test]
fn a_link_to_an_svg_opens_its_source() {
    for marked in ["![-[l]>ogo](logo.svg)\n", "[-[l]>ogo](logo.svg)\n"] {
        let mut p = linking(marked, &[("logo.svg", "<svg/>\n")]);
        assert_eq!(follow(&mut p), "t", "{marked:?}");
        assert_eq!(state(&p.ed), "-[<]>svg/>\n", "{marked:?}");
    }
}

#[test]
fn a_mail_link_opens_in_the_system_app() {
    let mut p = linking("[-[m]>ail](mailto:a@b.c)\n", &[]);
    assert_eq!(opened(&mut p), "mailto:a@b.c");
}

#[test]
fn a_mail_autolink_opens_in_the_system_app() {
    let mut p = linking("<-[a]>@b.c>\n", &[]);
    assert_eq!(opened(&mut p), "mailto:a@b.c");
}

#[test]
fn a_scheme_in_capitals_opens_in_the_system_app() {
    let mut p = linking("[-[s]>ite](HTTPS://example.com)\n", &[]);
    assert_eq!(opened(&mut p), "HTTPS://example.com");
}

#[test]
fn a_link_with_a_colon_but_no_url_names_a_file() {
    let mut p = linking("[-[x]>](notes.md:12)\n", &[("notes.md:12", "# N\n")]);
    assert_eq!(follow(&mut p), "t");
    assert_eq!(state(&p.ed), "-[#]> N\n");

    let mut p = linking("<-[m]>s-msdt:x>\n", &[]);
    let raised = follow(&mut p);
    assert!(
        raised.contains("no file") && raised.contains("ms-msdt:x"),
        "{raised}"
    );
}

#[test]
fn a_link_with_another_scheme_raises() {
    for (marked, scheme) in [
        ("[-[x]>](file:///tmp/x.exe)\n", "file:"),
        ("[-[x]>](ftp://example.com/a)\n", "ftp:"),
    ] {
        let mut p = linking(marked, &[]);
        let raised = follow(&mut p);
        assert!(
            raised.contains("opens only http, https and mailto links")
                && raised.contains(&format!("not {scheme}")),
            "{marked:?}: {raised}"
        );
    }
}

#[test]
fn an_image_link_to_another_file_opens_it() {
    let mut p = linking(
        "![-[s]>etup](setup.command)\n",
        &[("setup.command", "echo hi\n")],
    );
    assert_eq!(follow(&mut p), "t");
    assert_eq!(state(&p.ed), "-[e]>cho hi\n");
}

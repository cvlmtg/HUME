//! `picker-source-spawn!`'s Rust-side half: drives
//! `PickerSession::attach_source`/`Editor::drain_picker_source`
//! directly (no Scheme involved; see `picker_source_script.rs` for the
//! end-to-end builtin coverage), so these are unix-only (`sh`/`sleep`).

use super::*;

use crate::editor::input_stack::picker::{self, PickerItem};
use hume_platform::process::line_source::spawn_line_source;
use hume_platform::process::test_support::ShellGate;

/// Spawns `sh -c script` and attaches it to the already-open picker with
/// `ok_exit_codes`: the spawn-and-attach block every `sh`-based test below
/// needs before it can exercise `drain_picker_source`.
fn attach_sh(ed: &mut Editor, script: &str, ok_exit_codes: Vec<i32>) {
    let args = vec!["-c".to_string(), script.to_string()];
    let source = spawn_line_source(
        "sh",
        &args,
        hume_platform::process::Launch::with_process_path(std::path::Path::new(".")),
        b'\n',
        no_op_wake(),
    )
    .expect("spawn sh");
    ed.state
        .input
        .picker_mut()
        .unwrap()
        .attach_source(source, ok_exit_codes);
}

#[test]
fn end_to_end_drain_streams_lines_into_the_store() {
    let mut ed = editor_from("-[a]>bc\n");
    open_test_picker(&mut ed, &[]);

    attach_sh(&mut ed, "printf 'a\\nb\\nc\\n'", vec![0]);

    drain_sources_until(&mut ed, |ed| {
        let total_len = ed.state.input.picker().map(|p| p.total_len()).unwrap_or(0);
        total_len == 3 && source_detached(ed)
    });

    let picker = ed.state.input.picker().expect("picker still open");
    assert_eq!(picker.window(10).collect::<Vec<_>>(), vec!["a", "b", "c"]);
    assert!(
        !picker.has_source(),
        "source must detach once the reader disconnects"
    );
    assert!(
        ed.state.status_msg.text().is_none(),
        "a clean exit must not report anything"
    );
}

#[test]
fn a_nul_inside_a_line_shows_as_a_colon_but_the_payload_keeps_it() {
    let mut ed = editor_from("-[a]>bc\n");
    open_test_picker(&mut ed, &[]);

    attach_sh(&mut ed, "printf 'a\\000b\\nc\\n'", vec![0]);

    drain_sources_until(&mut ed, |ed| {
        ed.state.input.picker().map(|p| p.total_len()).unwrap_or(0) == 2
    });

    let picker = ed.state.input.picker().expect("picker still open");
    assert_eq!(
        picker.window(10).collect::<Vec<_>>(),
        vec!["a:b", "c"],
        "a NUL in the display must read as ':', the same field separator the tool prints without --null"
    );
    assert_eq!(
        picker.selected_index().map(|i| picker.payload(i)),
        Some(marker("a\0b")),
        "the payload must keep the raw NUL so a plugin's own split stays unambiguous"
    );
}

#[test]
fn a_query_with_a_colon_matches_a_line_whose_nul_shows_as_one() {
    let mut ed = editor_from("-[a]>bc\n");
    open_test_picker(&mut ed, &[]);
    for ch in "a:b".chars() {
        let _ = ed
            .state
            .input
            .picker_mut()
            .unwrap()
            .edit_query(key(ch).into());
    }

    attach_sh(&mut ed, "printf 'a\\000b\\nc\\n'", vec![0]);

    drain_sources_until(&mut ed, |ed| {
        ed.state.input.picker().map(|p| p.total_len()).unwrap_or(0) == 2
    });

    let picker = ed.state.input.picker().expect("picker still open");
    assert_eq!(picker.window(10).collect::<Vec<_>>(), vec!["a:b"]);
    assert_eq!(
        picker.selected_index().map(|i| picker.payload(i)),
        Some(marker("a\0b"))
    );
}

#[test]
fn coalesced_push_reranks_against_the_live_query() {
    let mut ed = editor_from("-[a]>bc\n");
    open_test_picker(&mut ed, &[]);
    let _ = ed
        .state
        .input
        .picker_mut()
        .unwrap()
        .edit_query(key('z').into());

    attach_sh(&mut ed, "printf 'abc\\nxyz\\n'", vec![0]);

    drain_sources_until(&mut ed, |ed| {
        ed.state.input.picker().map(|p| p.total_len()).unwrap_or(0) == 2
    });

    let picker = ed.state.input.picker().unwrap();
    assert_eq!(
        picker.matched_len(),
        1,
        "only the line matching the live query 'z' should rank"
    );
    assert_eq!(picker.window(10).collect::<Vec<_>>(), vec!["xyz"]);
}

#[test]
fn nonzero_exit_reports_a_status_message_with_stderr() {
    let mut ed = editor_from("-[a]>bc\n");
    open_test_picker(&mut ed, &[]);

    attach_sh(&mut ed, "echo boom >&2; exit 2", vec![0]);

    drain_sources_until(&mut ed, |ed| ed.state.status_msg.text().is_some());

    let msg = ed.state.status_msg.text().expect("status set");
    assert!(msg.contains("boom"), "got: {msg}");
    let error_entries = error_log(&ed).len();
    assert_eq!(error_entries, 1);
}

#[test]
fn exit_code_in_the_allowlist_reports_nothing() {
    let mut ed = editor_from("-[a]>bc\n");
    open_test_picker(&mut ed, &[]);

    // Exit 1 with nothing on stderr: the shape `rg` uses for "no matches".
    attach_sh(&mut ed, "exit 1", vec![0, 1]);

    drain_sources_until(&mut ed, source_detached);

    assert!(
        ed.state.status_msg.text().is_none(),
        "exit 1 is in the allowlist, must not report anything"
    );
    let error_entries = error_log(&ed).len();
    assert_eq!(error_entries, 0);
}

#[test]
fn exit_code_outside_the_allowlist_still_reports() {
    let mut ed = editor_from("-[a]>bc\n");
    open_test_picker(&mut ed, &[]);

    // Exit 2 (`rg`'s "bad regex") must still surface even with `1`
    // allowlisted for "no matches".
    attach_sh(&mut ed, "echo boom >&2; exit 2", vec![0, 1]);

    drain_sources_until(&mut ed, |ed| ed.state.status_msg.text().is_some());

    let msg = ed.state.status_msg.text().expect("status set");
    assert!(msg.contains("boom"), "got: {msg}");
}

#[test]
fn allowlist_omitting_zero_reports_a_successful_exit() {
    let mut ed = editor_from("-[a]>bc\n");
    open_test_picker(&mut ed, &[]);

    // `#:ok-exit-codes` is the complete allowlist, not an addition to
    // `ExitStatus::success` (see `UiHost::picker_source_spawn`'s doc): a
    // list that omits `0` must report even a clean exit. Pinned here as a
    // characterization test so this reads as the documented contract, not
    // as a bug to "fix" later.
    attach_sh(&mut ed, "exit 0", vec![1]);

    drain_sources_until(&mut ed, |ed| ed.state.status_msg.text().is_some());

    let msg = ed.state.status_msg.text().expect("status set");
    assert!(
        msg.contains("failed"),
        "an allowlist omitting 0 must report a successful exit, got: {msg}"
    );
}

#[test]
fn a_failed_source_with_no_stderr_reports_only_its_exit() {
    let mut ed = editor_from("-[a]>bc\n");
    open_test_picker(&mut ed, &[]);
    attach_sh(&mut ed, "exit 3", vec![0]);

    drain_sources_until(&mut ed, |ed| ed.state.status_msg.text().is_some());

    insta::assert_snapshot!(ed.state.status_msg.text().unwrap_or_default(), @"sh failed (exit code 3)");
}

#[test]
fn close_picker_kills_the_source_child() {
    let mut ed = editor_from("-[a]>bc\n");
    open_test_picker(&mut ed, &[]);

    let args = vec!["30".to_string()];
    let source = spawn_line_source(
        "sleep",
        &args,
        hume_platform::process::Launch::with_process_path(std::path::Path::new(".")),
        b'\n',
        no_op_wake(),
    )
    .expect("spawn sleep");
    let pid = source.pid();
    ed.state
        .input
        .picker_mut()
        .unwrap()
        .attach_source(source, vec![0]);

    picker::close_picker(&mut ed.state, &ed.view);

    assert!(
        !is_alive(pid),
        "closing the picker must kill its source child"
    );
}

#[test]
fn replacing_the_session_kills_the_previous_source_child() {
    let mut ed = editor_from("-[a]>bc\n");
    open_test_picker(&mut ed, &[]);

    let args = vec!["30".to_string()];
    let source = spawn_line_source(
        "sleep",
        &args,
        hume_platform::process::Launch::with_process_path(std::path::Path::new(".")),
        b'\n',
        no_op_wake(),
    )
    .expect("spawn sleep");
    let pid = source.pid();
    ed.state
        .input
        .picker_mut()
        .unwrap()
        .attach_source(source, vec![0]);

    // A fresh `open_picker` call replaces (and, via `close_picker`, drops)
    // whatever session was open, same as a second `picker-show!` from Scheme.
    open_test_picker(&mut ed, &[]);

    assert!(
        !is_alive(pid),
        "replacing the session must kill the old session's source child"
    );
}

#[test]
fn a_second_attach_source_kills_the_first_source_child() {
    let mut ed = editor_from("-[a]>bc\n");
    open_test_picker(&mut ed, &[]);

    let first_args = vec!["30".to_string()];
    let first = spawn_line_source(
        "sleep",
        &first_args,
        hume_platform::process::Launch::with_process_path(std::path::Path::new(".")),
        b'\n',
        no_op_wake(),
    )
    .expect("spawn sleep");
    let first_pid = first.pid();
    ed.state
        .input
        .picker_mut()
        .unwrap()
        .attach_source(first, vec![0]);

    let second_args = vec!["30".to_string()];
    let second = spawn_line_source(
        "sleep",
        &second_args,
        hume_platform::process::Launch::with_process_path(std::path::Path::new(".")),
        b'\n',
        no_op_wake(),
    )
    .expect("spawn sleep");
    ed.state
        .input
        .picker_mut()
        .unwrap()
        .attach_source(second, vec![0]);

    assert!(
        !is_alive(first_pid),
        "attaching a second source must kill the first (re-spawn-replaces-source semantics)"
    );
}

// ── `attach_source`'s `supersedes_rows`: a live session's own requery
// ── swaps its first batch in instead of appending — see `PickerSession::push`
// ── and `AttachedSource::supersedes_rows`'s docs in `picker.rs`.

#[test]
fn live_session_first_batch_after_attach_replaces_the_previous_rows() {
    let mut ed = editor_from("-[a]>bc\n");
    open_live_test_picker(&mut ed);
    {
        let session = ed.state.input.picker_mut().unwrap();
        session.push(vec![
            PickerItem::line("stale-a".to_owned()),
            PickerItem::line("stale-b".to_owned()),
        ]);
        session.move_selection(1, 10);
    }
    assert_eq!(ed.state.input.picker().unwrap().selected(), 1);

    attach_sh(&mut ed, "printf 'fresh\\n'", vec![0]);

    drain_sources_until(&mut ed, |ed| {
        ed.state.input.picker().map(|p| p.total_len()).unwrap_or(0) == 1
    });

    let picker = ed.state.input.picker().unwrap();
    assert_eq!(
        picker.window(10).collect::<Vec<_>>(),
        vec!["fresh"],
        "a live session's newly attached source must replace the previous \
         query's rows wholesale on its first batch, not append to them"
    );
    assert_eq!(
        picker.selected(),
        0,
        "the wholesale swap must reset the cursor"
    );
}

#[test]
fn live_session_second_batch_from_the_same_source_appends() {
    let mut ed = editor_from("-[a]>bc\n");
    open_live_test_picker(&mut ed);
    let dir = tempfile::tempdir().unwrap();
    let gate = ShellGate::new(dir.path().join("gate"));

    attach_sh(
        &mut ed,
        &format!("printf 'first\\n'; {}; printf 'second\\n'", gate.wait_sh()),
        vec![0],
    );

    drain_sources_until(&mut ed, |ed| {
        ed.state.input.picker().map(|p| p.total_len()).unwrap_or(0) >= 1
    });
    assert_eq!(
        ed.state
            .input
            .picker()
            .unwrap()
            .window(10)
            .collect::<Vec<_>>(),
        vec!["first"],
        "the first batch after attach must replace (wholesale, not append)"
    );

    gate.open();
    drain_sources_until(&mut ed, |ed| {
        ed.state.input.picker().map(|p| p.total_len()).unwrap_or(0) == 2
    });
    assert_eq!(
        ed.state
            .input
            .picker()
            .unwrap()
            .window(10)
            .collect::<Vec<_>>(),
        vec!["first", "second"],
        "a later batch from the SAME source must append, not replace again"
    );
}

/// A source still attached after a keystroke (its stop is queued, not yet
/// run) delivers rows for the query it was spawned for, so a render of them
/// gets that query, not the one being typed, and the requery of the typed
/// one stays out.
#[test]
fn a_stale_sources_late_batch_keeps_the_query_its_rows_answer() {
    let mut ed = editor_from("-[a]>bc\n");
    open_live_test_picker(&mut ed);
    let picker_total = |ed: &Editor| ed.state.input.picker().map_or(0, |p| p.total_len());
    let render_query = |ed: &Editor| ed.state.input.picker().unwrap().render_query().to_owned();
    let _ = ed
        .state
        .input
        .picker_mut()
        .unwrap()
        .edit_query(key('a').into());
    let dir = tempfile::tempdir().unwrap();
    let gate = ShellGate::new(dir.path().join("gate"));

    attach_sh(
        &mut ed,
        &format!("printf 'first\\n'; {}; printf 'second\\n'", gate.wait_sh()),
        vec![0],
    );
    drain_sources_until(&mut ed, |ed| picker_total(ed) == 1);
    assert_eq!(render_query(&ed), "a");

    let _ = ed
        .state
        .input
        .picker_mut()
        .unwrap()
        .edit_query(key('b').into());
    gate.open();
    drain_sources_until(&mut ed, |ed| picker_total(ed) == 2);
    assert_eq!(render_query(&ed), "a");
    let session = ed.state.input.picker().unwrap();
    assert!(
        session.is_pending() && session.rows_due(),
        "rows of the query typed before are not the requery's answer"
    );

    attach_sh(&mut ed, "printf 'fresh\\n'", vec![0]);
    drain_sources_until(&mut ed, |ed| {
        ed.state
            .input
            .picker()
            .is_some_and(|p| p.window(10).eq(["fresh"]))
    });
    assert_eq!(render_query(&ed), "ab");
}

/// A source the user typed past before its first batch delivers rows of its
/// own query: they replace the rows shown, and the requery of the typed
/// query stays out.
#[test]
fn a_stale_sources_first_batch_leaves_the_requery_out() {
    let mut ed = editor_from("-[a]>bc\n");
    open_live_test_picker(&mut ed);
    let _ = ed
        .state
        .input
        .picker_mut()
        .unwrap()
        .edit_query(key('a').into());
    attach_sh(&mut ed, "printf 'first\\n'", vec![0]);
    let _ = ed
        .state
        .input
        .picker_mut()
        .unwrap()
        .edit_query(key('b').into());

    drain_sources_until(&mut ed, |ed| {
        ed.state.input.picker().is_some_and(|p| p.total_len() == 1)
    });
    let session = ed.state.input.picker().unwrap();
    assert_eq!(session.render_query(), "a");
    assert!(
        session.rows_due(),
        "rows of the query typed before are not the requery's answer"
    );
}

#[test]
fn filter_session_attach_source_still_appends_not_replaces() {
    let mut ed = editor_from("-[a]>bc\n");
    open_test_picker(&mut ed, &[]);
    ed.state
        .input
        .picker_mut()
        .unwrap()
        .push(vec![PickerItem::line("seeded".to_owned())]);

    attach_sh(&mut ed, "printf 'fresh\\n'", vec![0]);

    drain_sources_until(&mut ed, |ed| {
        ed.state.input.picker().map(|p| p.total_len()).unwrap_or(0) == 2
    });
    assert_eq!(
        ed.state
            .input
            .picker()
            .unwrap()
            .window(10)
            .collect::<Vec<_>>(),
        vec!["seeded", "fresh"],
        "a non-live (`picker-show!`) session's attached source must still append \
         to whatever was already seeded, not replace it. `supersedes_rows` \
         is only set for a live session"
    );
}

#[test]
fn explicit_replace_while_a_source_is_attached_consumes_supersede_so_the_next_batch_appends() {
    let mut ed = editor_from("-[a]>bc\n");
    open_live_test_picker(&mut ed);

    attach_sh(&mut ed, "sleep 0.3; printf 'streamed\\n'", vec![0]);
    // Nothing has arrived yet (the child is still sleeping), so an explicit
    // replace must consume the still-armed `supersedes_rows` flag itself,
    // so the source's own later batch doesn't wholesale-replace this list
    // right back out.
    ed.state
        .input
        .picker_mut()
        .unwrap()
        .replace(vec![PickerItem::line("explicit".to_owned())]);

    drain_sources_until(&mut ed, |ed| {
        ed.state.input.picker().map(|p| p.total_len()).unwrap_or(0) == 2
    });
    assert_eq!(
        ed.state
            .input
            .picker()
            .unwrap()
            .window(10)
            .collect::<Vec<_>>(),
        vec!["explicit", "streamed"],
        "the source's own batch must append to what `replace` just set, not \
         wholesale-replace it again"
    );
}

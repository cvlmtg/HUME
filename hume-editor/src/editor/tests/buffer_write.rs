//! `buffer-write` and `buffer-write-all`: the editor commands a key or a
//! script's `call!` saves with.

use super::before_save::{dirty_editor, on_disk, traces, two_dirty_buffers, type_edit};
use super::*;
use hume_core::BindMode;
use hume_scripting::host::CommandDispatch;
use pretty_assertions::assert_eq;

/// Binds `Ctrl-s` to `command` and presses it, settling as the run loop does.
fn press_bound(ed: &mut Editor, command: &str) {
    bind_global(ed, BindMode::Normal, &[key_ctrl('s')], command);
    ed.feed_event(key_ctrl('s'));
}

/// What `(call! "buffer-write" pane)` yields.
fn call_buffer_write(ed: &mut Editor, pane: hume_core::PaneRef) -> bool {
    live_host!(ed)
        .run_command_sync("buffer-write", pane, NativeCall::default())
        .expect("buffer-write runs through a pane showing its buffer")
}

const SYNC_HANDLER: &str = r#"
(register-hook! 'on-before-buffer-save
  (lambda (pane) (log! 'trace "before") (call! "delete" pane)))
"#;

const TRACE_HANDLER: &str = r#"
(register-hook! 'on-before-buffer-save (lambda (buffer) (log! 'trace "before")))
"#;

const HELD_HANDLER: &str = r#"
(define held-done #f)
(register-hook! 'on-before-buffer-save (lambda (pane done) (set! held-done done)))
(define-typed-command! "finish" "" (lambda () (held-done)))
"#;

#[test]
fn a_key_bound_to_buffer_write_saves_the_buffer() {
    let (mut ed, file, _dir) = dirty_editor();
    type_edit(&mut ed);

    press_bound(&mut ed, "buffer-write");

    assert_eq!(on_disk(&file), "xab\n");
    assert!(!ed.state.has_unsaved_changes(ed.focused_buffer_id()));
    assert_eq!(status(&ed), "Written 1 lines");
}

#[test]
fn a_call_through_another_pane_saves_that_panes_buffer() {
    let (mut ed, file_a, _dir) = dirty_editor();
    ed.resize_terminal(80, 25);
    let pane_a = focused_pane(&ed);
    let (path_b, file_b) = temp_file("yy\n");
    ed.execute_typed("vsplit", Some(path_b.to_str().unwrap()))
        .unwrap();
    type_edit(&mut ed);
    assert_ne!(ed.view.focused_pane(), pane_a.pane(), "setup");

    assert!(call_buffer_write(&mut ed, pane_a));
    ed.settle();

    assert_eq!(on_disk(&file_a), "ab\n");
    assert_eq!(on_disk(&file_b), "yy\n");
}

#[test]
fn a_buffer_with_no_file_is_refused() {
    let mut ed = editor_from("-[a]>b\n");
    let pane = focused_pane(&ed);

    assert!(!call_buffer_write(&mut ed, pane));

    assert_eq!(status(&ed), "no file name");
}

#[test]
fn a_locked_buffer_is_refused() {
    let (mut ed, file) = editor_with_file("-[h]>ello\n", "hello\n");
    ed.handle_key(key('d'));
    ed.execute_typed("ro", None).unwrap();
    let pane = focused_pane(&ed);

    assert!(!call_buffer_write(&mut ed, pane));
    ed.settle();

    assert_eq!(status(&ed), read_only_refusal(&ed));
    assert_eq!(on_disk(&file), "hello\n");
}

#[test]
fn a_second_write_while_handlers_hold_the_first_is_refused() {
    let (mut ed, file, dir) = dirty_editor();
    run(&mut ed, dir.path(), HELD_HANDLER);
    let pane = focused_pane(&ed);

    assert!(call_buffer_write(&mut ed, pane));
    ed.settle();
    assert!(!call_buffer_write(&mut ed, pane));
    ed.settle();

    assert_eq!(status(&ed), "save in progress");
    assert_eq!(on_disk(&file), "zz\n");
}

#[test]
fn a_file_changed_on_disk_is_left_as_it_is() {
    let (mut ed, file, _dir) = dirty_editor();
    type_edit(&mut ed);
    std::fs::write(&file, "changed by someone else\n").unwrap();

    press_bound(&mut ed, "buffer-write");

    assert_eq!(on_disk(&file), "changed by someone else\n");
    assert_eq!(status(&ed), "file has changed on disk (add ! to override)");
    assert!(ed.state.has_unsaved_changes(ed.focused_buffer_id()));
}

#[test]
fn a_before_save_handlers_edit_lands_in_the_written_file() {
    let (mut ed, file, dir) = dirty_editor();
    run(&mut ed, dir.path(), SYNC_HANDLER);

    press_bound(&mut ed, "buffer-write");

    assert_eq!(on_disk(&file), "b\n");
    assert_eq!(traces(&ed), ["before"]);
}

#[test]
fn a_handler_taking_done_holds_the_write() {
    let (mut ed, file, dir) = dirty_editor();
    run(&mut ed, dir.path(), HELD_HANDLER);

    press_bound(&mut ed, "buffer-write");
    assert_eq!(on_disk(&file), "zz\n", "the write waits for done");

    type_cmd(&mut ed, ":finish");
    ed.settle();
    assert_eq!(on_disk(&file), "ab\n");
}

#[test]
fn buffer_write_all_saves_every_modified_file() {
    let (mut ed, file_a, file_b, _dir) = two_dirty_buffers();

    press_bound(&mut ed, "buffer-write-all");

    assert_eq!(on_disk(&file_a), "xab\n");
    assert_eq!(on_disk(&file_b), "xyy\n");
    assert_eq!(status(&ed), "Written 2 file(s)");
}

#[test]
fn buffer_write_all_names_a_locked_file_it_skips() {
    let (mut ed, file_a, file_b, _dir) = two_dirty_buffers();
    ed.execute_typed("ro", None).unwrap();
    let locked = ed.doc().display_name();

    press_bound(&mut ed, "buffer-write-all");

    assert_eq!(on_disk(&file_a), "xab\n");
    assert_eq!(on_disk(&file_b), "yy\n");
    assert_eq!(status(&ed), format!("Skipped (read-only): {locked}"));
}

#[test]
fn buffer_write_all_raises_the_event_for_each_file_it_writes() {
    let (mut ed, file_a, file_b, dir) = two_dirty_buffers();
    run(&mut ed, dir.path(), TRACE_HANDLER);

    press_bound(&mut ed, "buffer-write-all");

    assert_eq!(traces(&ed), ["before", "before"]);
    assert_eq!(on_disk(&file_a), "xab\n");
    assert_eq!(on_disk(&file_b), "xyy\n");
}

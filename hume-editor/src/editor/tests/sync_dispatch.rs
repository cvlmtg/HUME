use super::*;
use hume_platform::dirs::Dirs;
use hume_scripting::host::NativeCall;

use crate::editor::host_impl::EditorHostImpl;
use crate::testing::MockHost;
use hume_scripting::host::{CommandDispatch, CommandReads, CursorHost};
use hume_scripting::testing::defined_command;

// ── Unit tests: run_command_sync ──────────────────────────────────────────────

/// `run_command_sync` for a `Motion` command must immediately update the cursor
/// position, with no queue involved.
#[test]
fn run_command_sync_motion_moves_cursor() {
    // "-[a]>bc\n": cursor at position 0.
    let mut ed = editor_from("-[a]>bc\n");
    assert_eq!(state(&ed), "-[a]>bc\n", "cursor must start at 0");
    let _bid = ed.focused_buffer_id();
    let pane = focused_pane(&ed);

    {
        let mut host = live_host!(ed);
        // move-right is a Motion, so it must dispatch synchronously.
        host.run_command_sync(
            "move-right",
            pane,
            NativeCall {
                count: Count::typed(1),
                ..NativeCall::default()
            },
            hume_scripting::Standing::for_test(None),
        )
        .expect("run_command_sync must not error for move-right");
    }

    assert_eq!(
        state(&ed),
        "a-[b]>c\n",
        "cursor must be at 1 after sync move-right"
    );
}

/// `run_command_sync` for an `EditorCmd` (the fourth native variant) must apply
/// its effect immediately, not queue it.
#[test]
fn run_command_sync_editor_cmd_runs_sync() {
    // Buffer "abc\n", selection on 'a'. Delete it via the normal keymap path to
    // create an undoable revision, then undo via run_command_sync.
    let mut ed = editor_from("-[a]>bc\n");
    ed.execute_keymap_command("delete", Count::typed(1), false);
    // Buffer is now "bc\n"; cursor should be at 0.
    assert_eq!(
        state(&ed),
        "-[b]>c\n",
        "pre-condition: cursor at 0 after delete"
    );
    let _bid = ed.focused_buffer_id();
    let pane = focused_pane(&ed);

    {
        let mut host = live_host!(ed);
        host.run_command_sync(
            "undo",
            pane,
            NativeCall {
                count: Count::typed(1),
                ..NativeCall::default()
            },
            hume_scripting::Standing::for_test(None),
        )
        .expect("run_command_sync must not error for undo");
    }

    // After undo the deleted 'a' must be restored and cursor back at 0 on "abc\n".
    assert_eq!(
        state(&ed),
        "-[a]>bc\n",
        "undo via run_command_sync must restore the deleted character with cursor at 0"
    );
}

/// `run_command_sync` for an unknown name must return `Err`.
#[test]
fn run_command_sync_unknown_name_errors() {
    let mut ed = editor_from("-[a]>bc\n");
    let _bid = ed.focused_buffer_id();
    let pane = focused_pane(&ed);
    let mut host = live_host!(ed);
    let result = host.run_command_sync(
        "no-such-command-xyzzy",
        pane,
        NativeCall {
            count: Count::typed(1),
            ..NativeCall::default()
        },
        hume_scripting::Standing::for_test(None),
    );
    assert!(result.is_err(), "unknown command must return Err");
}

/// `run_command_sync` on a native command that refuses outright (here:
/// `pane-vsplit` too small to fit; see `multi_pane/split_layout.rs`'s
/// `vsplit_too_narrow_is_noop_with_warning` for the Rust-level guard this
/// exercises through the script sync path) must return `Ok(false)`, the
/// value a script's `call!` answers.
#[test]
fn run_command_sync_returns_false_when_the_split_is_refused() {
    let mut ed = editor_from("-[h]>ello\n");
    let panes_before = ed.view.panes.len();

    let mut ctx = hume_engine::pipeline::RenderContext::new();
    ed.resize_terminal(20, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx); // width 20 < 2*MIN_PANE_WIDTH(10)+1 = 21
    let _bid = ed.focused_buffer_id();
    let pane = focused_pane(&ed);

    let ran = {
        let mut host = live_host!(ed);
        host.run_command_sync(
            "pane-vsplit",
            pane,
            NativeCall {
                count: Count::typed(1),
                ..NativeCall::default()
            },
            hume_scripting::Standing::for_test(None),
        )
        .expect("a refused split is Ok(false), not an Err")
    };

    assert!(!ran, "a too-small split must report Ok(false)");
    assert_eq!(
        ed.view.panes.len(),
        panes_before,
        "a refused split must not create a pane"
    );
}

/// The success-side counterpart: a split that fits must return `Ok(true)`.
/// Together with the refused case, this shows `run_command_sync` reports the
/// real outcome of `pane-vsplit` instead of a constant.
#[test]
fn run_command_sync_returns_true_on_a_successful_split() {
    let mut ed = editor_from("-[h]>ello\n");
    let panes_before = ed.view.panes.len();

    let mut ctx = hume_engine::pipeline::RenderContext::new();
    ed.resize_terminal(80, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    let _bid = ed.focused_buffer_id();
    let pane = focused_pane(&ed);

    let ran = {
        let mut host = live_host!(ed);
        host.run_command_sync(
            "pane-vsplit",
            pane,
            NativeCall {
                count: Count::typed(1),
                ..NativeCall::default()
            },
            hume_scripting::Standing::for_test(None),
        )
        .expect("run_command_sync must not error for a fitting split")
    };

    assert!(ran, "a split that fits must report Ok(true)");
    assert_eq!(
        ed.view.panes.len(),
        panes_before + 1,
        "a successful split must create exactly one new pane"
    );
}

/// `current_line_number` must reflect a live position change across lines.
#[test]
fn current_line_number_reads_live_position() {
    // Two-line buffer: "ab\ncd\n"; cursor on line 0.
    let mut ed = editor_from("-[a]>b\ncd\n");
    let _bid = ed.focused_buffer_id();
    let pane = focused_pane(&ed);
    let before = live_host!(ed)
        .pane_cursor_line(hume_scripting::host::ShownHandle::for_test(pane))
        .expect("line before");
    assert_eq!(before.index(), 0, "cursor starts on line 0");

    // move-down crosses to line 1.
    {
        live_host!(ed)
            .run_command_sync(
                "move-down",
                pane,
                NativeCall {
                    count: Count::typed(1),
                    ..NativeCall::default()
                },
                hume_scripting::Standing::for_test(None),
            )
            .unwrap();
    }

    let after = live_host!(ed)
        .pane_cursor_line(hume_scripting::host::ShownHandle::for_test(pane))
        .expect("line after");
    assert_eq!(
        after.index(),
        1,
        "current_line_number must reflect the sync move to line 1"
    );
}

/// `run_command_sync` for a `Selection` command must immediately update the
/// selection.
#[test]
fn run_command_sync_selection_updates_sel() {
    // "-[a]>bc\n": cursor at 0, single-char selection covering 'a'.
    let mut ed = editor_from("-[a]>bc\n");
    let _bid = ed.focused_buffer_id();
    let pane = focused_pane(&ed);
    {
        let mut host = live_host!(ed);
        // select-line is a Selection command.
        host.run_command_sync(
            "select-line",
            pane,
            NativeCall {
                count: Count::typed(1),
                ..NativeCall::default()
            },
            hume_scripting::Standing::for_test(None),
        )
        .expect("run_command_sync must not error for select-line");
    }
    // select-line covers the full line "abc\n" (inclusive); head lands on '\n' at position 3.
    assert_eq!(
        state(&ed),
        "-[abc\n]>",
        "select-line must cover the full line with head on '\\n' (inclusive selection)"
    );
}

// ── Native command arguments ──────────────────────────────────────────────────

/// `(call! "move-right" pane #:count 5)` moves the cursor five positions before
/// the call returns: `call_keywords` reads `#:count 5` as a typed count of five,
/// which `run_command_sync` receives in its `NativeCall`.
#[test]
fn call_bang_count_arg_dispatches_synchronously() {
    let mut ed = editor_from("-[a]>bcdef\n");

    attach_script(
        &mut ed,
        r#"(define-command! "move-right-5" "" (lambda (pane) (call! "move-right" pane #:count 5)))"#,
    );
    ed.execute_keymap_command("move-right-5", Count::typed(1), false);

    let idx = ed
        .state
        .panes
        .entries
        .shown(&ed.view.panes, ed.view.focused_pane())
        .view(ed.doc().text())
        .primary()
        .head()
        .offset();
    assert_eq!(
        idx,
        co(5),
        "cursor must be at position 5 after (call! \"move-right\" pane #:count 5)"
    );
}

/// A native command has no binding of its own in a script: its bare name
/// is unbound and `call!` reaches the command. `delete` stays SRFI 1's
/// procedure, while `(call! "delete" pane)` runs the command.
#[test]
fn a_native_command_is_reached_through_call_bang_only() {
    let mut ed = editor_from("a-[b]>c\n");
    attach_script(
        &mut ed,
        r#"(define-command! "bare" "" (lambda (pane) (move-left pane)))
           (define-command! "called" "" (lambda (pane) (call! "move-left" pane)))
           (define-command! "both-deletes" ""
             (lambda (pane)
               (log! 'warning (apply string-append (delete "b" (list "a" "b" "c"))))
               (call! "delete" pane)))"#,
    );

    ed.execute_keymap_command("bare", Count::typed(1), false);
    assert_eq!(state(&ed), "a-[b]>c\n");
    let errors = error_log(&ed);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].starts_with("unbound variable move-left"),
        "{errors:?}"
    );

    ed.execute_keymap_command("called", Count::typed(1), false);
    assert_eq!(state(&ed), "-[a]>bc\n");

    ed.execute_keymap_command("both-deletes", Count::typed(1), false);
    assert_eq!(state(&ed), "-[b]>c\n");
    assert_eq!(warning_log(&ed), ["ac"]);
}

/// `(call! "move-right" pane "garbage")` raises and leaves the cursor where it
/// was: `move-right` takes no operand, so `run_command_sync` refuses the call
/// before the command runs.
#[test]
fn call_bang_malformed_arg_to_native_cmd_errors_without_side_effect() {
    let mut ed = editor_from("-[a]>bc\n");

    attach_script(
        &mut ed,
        r#"(define-command! "move-right-bad" "" (lambda (pane) (call! "move-right" pane "garbage")))"#,
    );

    // execute_keymap_command reports errors to the status bar rather than panicking;
    // check the cursor did not move (the script error aborted the eval).
    let before = state(&ed);
    ed.execute_keymap_command("move-right-bad", Count::typed(1), false);
    let after = state(&ed);
    assert_eq!(
        before, after,
        "cursor must not move when native arg is malformed"
    );
}

// ── Case B integration test ───────────────────────────────────────────────────

/// **Case B**: a script function can observe the effect of `(move-down pane)` in
/// the same eval via `(pane-cursor-line pane)`.
///
/// The discriminating logic:
/// - Start on line 1.  Call `(move-down pane)`.
/// - Cursor is immediately on line 2 (index 1), so the `(when (=
///   (pane-cursor-line pane) 1) ...)` arm fires and calls `(move-down pane)`
///   a second time → final line 3.
#[test]
fn case_b_sync_cursor_read_reflects_motion() {
    // "-[a]>\nb\nc\n": cursor on line 1.
    let mut ed = editor_from("-[a]>\nb\nc\n");

    attach_script(
        &mut ed,
        r#"(define-command! "test-case-b" "Case B probe"
                 (lambda (pane)
                   (call! "move-down" pane)
                   (when (= (pane-cursor-line pane) 1)
                     (call! "move-down" pane))))"#,
    );

    ed.execute_keymap_command("test-case-b", Count::typed(1), false);

    let final_state = state(&ed);
    // Both moves ran inside the lambda → cursor on line 3, "a\nb\n-[c]>\n".
    assert_eq!(
        final_state, "a\nb\n-[c]>\n",
        "sync dispatch: (pane-cursor-line pane) must reflect (call! \"move-down\") effect within same eval"
    );
}

// ── Scheme and dot-repeat ─────────────────────────────────────────────────────

/// Binds `body`, a script command taking the pane, to F2 in Normal mode,
/// after `d` has recorded a change to repeat. Returns the F2 key.
fn bind_f2_after_a_delete(ed: &mut Editor, body: &str) -> CanonicalKey {
    use hume_core::BindMode;

    attach_script(
        ed,
        &format!(r#"(define-command! "f2-body" "" (lambda (pane) {body}))"#),
    );
    let f2 = key_f2();
    bind_global(ed, BindMode::Normal, &[f2], "f2-body");
    ed.feed_key(key('d'));
    assert!(
        ed.state.last_action().is_some(),
        "setup: `d` records a change"
    );
    f2
}

#[test]
fn call_repeat_last_action_raises_and_repeats_nothing() {
    let mut ed = editor_from("-[foo]> bar\n");
    let f2 = bind_f2_after_a_delete(&mut ed, r#"(call! "repeat-last-action" pane)"#);
    ed.feed_key(key('w'));
    let before = state(&ed);
    ed.feed_key(f2);
    assert!(has_error(&ed, "'repeat-last-action': runs only from a key"));
    assert_eq!(state(&ed), before);
}

#[test]
fn call_repeat_last_action_stops_the_script_before_its_next_call() {
    let mut ed = editor_from("-[foo]> bar\nbaz\n");
    let f2 = bind_f2_after_a_delete(
        &mut ed,
        r#"(call! "repeat-last-action" pane) (call! "move-down" pane)"#,
    );
    ed.feed_key(key('w'));
    let before = state(&ed);
    ed.feed_key(f2);
    assert!(has_error(&ed, "'repeat-last-action': runs only from a key"));
    assert_eq!(state(&ed), before);
}

// ── Agreement test ────────────────────────────────────────────────────────────

/// `call_target` classifies every registered mappable command as the
/// registry holds it: a native command is `Native`, a script command or a
/// lazy stub is not, and only a key-only command is refused.
///
/// The expected answer comes from a hand-written exhaustive match (no `_`)
/// inside this test, re-stating the four-variant native set from first
/// principles.
#[test]
fn call_target_agrees_with_the_registry() {
    use crate::editor::registry::{MappableCommand, NativeCommand};
    use hume_scripting::host::CallTarget;

    let mut ed = editor_from("-[a]>\n");

    // Exhaustive match, no `_`: a new MappableCommand variant is a compile
    // error here too.
    let oracle = |cmd: &MappableCommand| -> bool {
        match cmd {
            MappableCommand::Native(
                NativeCommand::Motion { .. }
                | NativeCommand::Selection { .. }
                | NativeCommand::Edit { .. }
                | NativeCommand::EditorCmd { .. },
            ) => true,
            MappableCommand::ScriptBacked(_) | MappableCommand::Lazy { .. } => false,
        }
    };

    // Collect under an immutable registry borrow first; `live_host!` below
    // needs the registry free.
    let expected: Vec<(String, bool, bool)> = ed
        .state
        .config
        .registry
        .names()
        .filter_map(|name| {
            ed.state
                .config
                .registry
                .get_mappable(name)
                .map(|cmd| (name.to_owned(), oracle(cmd), cmd.meta().key_only))
        })
        .collect();
    assert!(
        !expected.is_empty(),
        "registry must have at least one mappable command"
    );

    for (name, native, key_only) in &expected {
        let host = live_host!(ed);
        match host.call_target(name) {
            Ok(target) => assert_eq!(
                matches!(target, CallTarget::Native),
                *native,
                "call_target() disagrees with the expected native set for '{name}'"
            ),
            Err(msg) => assert!(
                *key_only && msg.contains("runs only from a key"),
                "only a key-only command is refused, '{name}' got: {msg}"
            ),
        }
    }
}

// ── Bookkeeping parity tests ──────────────────────────────────────────────────
//
// Each test verifies that a command dispatched from Scheme via (call!)
// produces the same bookkeeping as a direct keypress on the same command.

/// **Register prefix**: `(set-register-prefix! "0") (call! "yank" pane)` must
/// route the yank to register `0`, not to the kill ring or clipboard.
#[test]
fn script_call_native_respects_register_prefix() {
    let mut ed = editor_from("-[hello]>\n");

    // Register '0' is a valid named storage register (digit registers: 0–9).
    attach_script(
        &mut ed,
        r#"(define-command! "yank-to-0" ""
                 (lambda (pane)
                   (set-register-prefix! "0")
                   (call! "yank" pane)))"#,
    );
    ed.execute_keymap_command("yank-to-0", Count::typed(1), false);

    // Register '0' must hold "hello" (the selection content).
    let contents: Vec<String> = ed
        .state
        .registers
        .read('0')
        .map(|s| s.iter().map(|p| p.text().to_owned()).collect())
        .unwrap_or_default();
    assert!(
        !contents.is_empty() && contents[0].contains("hello"),
        "register '0' must hold yanked text 'hello'; got {:?}",
        contents
    );
}

/// **Dot-repeat**: a repeatable native command invoked via Scheme must
/// set the recorded change so `.` can replay it.
///
/// `commands::run` begins the change through `replay::record_change`.
#[test]
fn script_call_repeatable_cmd_sets_dot_repeat() {
    let mut ed = editor_from("-[foo]> bar\n");

    attach_script(
        &mut ed,
        r#"(define-command! "script-delete" ""
                 (lambda (pane) (call! "delete" pane)))"#,
    );

    ed.execute_keymap_command("script-delete", Count::typed(1), false);
    // `delete` is repeatable, so the recorded change must be set.
    assert!(
        ed.state.last_action().is_some(),
        "the recorded change must be set after script (call! \"delete\" pane)"
    );
    assert_eq!(
        ed.state.last_action().map(|a| a.command.as_ref()),
        Some("delete"),
    );

    // Now press `.`: it must replay the delete.
    ed.feed_key(key('w')); // move to "bar"
    let buf_before = ed.doc().text().to_string();
    ed.feed_key(key('.')); // dot-repeat
    let buf_after = ed.doc().text().to_string();
    assert_ne!(
        buf_before, buf_after,
        "dot-repeat must apply the delete again"
    );
}

/// **Jump list**: an explicit-jump EditorCmd (`goto-buffer-end`) invoked
/// via Scheme must push a `JumpEntry` so Ctrl-o can return.
///
/// The entry comes from the `with_jump` call in `commands::run`.
#[test]
fn script_call_jump_cmd_records_jump_entry() {
    // 10-line buffer so goto-buffer-end causes a large line delta.
    let content = "-[l]>ine1\nline2\nline3\nline4\nline5\nline6\nline7\nline8\nline9\nline10\n";
    let mut ed = editor_from(content);

    attach_script(
        &mut ed,
        r#"(define-command! "script-goto-end" ""
                 (lambda (pane) (call! "goto-buffer-end" pane)))"#,
    );

    let pane_id = ed.view.focused_pane();
    let bid = ed.focused_buffer_id();
    let _pane = focused_pane(&ed);
    // Fresh editor: no jump entries yet.
    let had_entries_before = ed.state.panes.entries[pane_id]
        .jumps
        .entries_for_buffer(bid);
    ed.execute_keymap_command("script-goto-end", Count::typed(1), false);
    let has_entries_after = ed.state.panes.entries[pane_id]
        .jumps
        .entries_for_buffer(bid);
    assert!(
        !had_entries_before && has_entries_after,
        "jump list must gain entries after script (call! \"goto-buffer-end\" pane)"
    );
}

/// **Paste session**: `(call! "paste-after" pane)` followed by
/// `(call! "move-down" pane)` in one body must commit the paste session so that
/// one undo step reverts the paste cleanly.
///
/// The commit happens in `commands::run`'s `step_paste_commit`.
#[test]
fn script_call_paste_then_motion_commits_paste_session() {
    // Seed the kill ring with "hello". Plain paste-after's bare (no "<reg>
    // prefix) source is always the kill-ring head, with no stamp consultation.
    let mut ed = editor_from("-[w]>orld\n");
    seed_ring(&mut ed, &["hello"]);

    attach_script(
        &mut ed,
        r#"(define-command! "paste-and-move" ""
                 (lambda (pane)
                   (call! "paste-after" pane)
                   (call! "move-down" pane)))"#,
    );
    ed.execute_keymap_command("paste-and-move", Count::typed(1), false);

    let buf_after_paste = ed.doc().text().to_string();
    assert!(
        buf_after_paste.contains("hello"),
        "paste must have inserted 'hello'; got: {buf_after_paste:?}"
    );

    // Undo: the paste session must be committed so this single undo removes the paste.
    ed.feed_key(key('u'));
    let buf_after_undo = ed.doc().text().to_string();
    assert!(
        !buf_after_undo.contains("hello"),
        "undo must revert the paste; 'hello' still present in: {buf_after_undo:?}"
    );
}

/// **Source order**: a script body `(call! my-script-cmd) (call! "delete" pane)`
/// must execute the script command first, then the delete, not reversed.
///
/// Under the in-script dispatch model: `script-move-right` is applied inline as a Scheme
/// funcall (no Rust queue); `delete` is a native and runs synchronously via
/// `%call-native!`. Source order is preserved by the call stack.
#[test]
fn script_call_source_order_native_after_script() {
    // Buffer "ab\n", cursor on 'a'. The script command moves right; delete then
    // deletes 'b'.
    let mut ed = editor_from("-[a]>b\n");

    attach_script(
        &mut ed,
        r#"(define-command! "script-move-right" ""
                 (lambda (pane) (call! "move-right" pane)))
               (define-command! "order-test" ""
                 (lambda (pane)
                   (call! "script-move-right" pane)
                   (call! "delete" pane)))"#,
    );
    ed.execute_keymap_command("order-test", Count::typed(1), false);

    assert_eq!(
        ed.doc().text().to_string(),
        "a\n",
        "source order: move-right must run before delete, leaving 'a'"
    );
}

/// **Native count preserved across plugin→native chain**: a native
/// command that follows a plugin command in the same body must use its own count.
///
/// `noop-script` is applied inline (no effect); `(call! "move-down" pane #:count 3)`
/// reaches `run_command_sync` through `%call-native!` with the typed count of
/// three `call_keywords` reads, and moves down three lines.
#[test]
fn script_native_via_call_preserves_own_count() {
    // Buffer with at least 5 lines; cursor starts at line 1.
    let content = "-[a]>\nb\nc\nd\ne\n";
    let mut ed = editor_from(content);

    // noop-script is a no-op plugin command; move-down 3 runs sync via %call-native!.
    attach_script(
        &mut ed,
        r#"(define-command! "noop-script" "" (lambda () #t))
               (define-command! "count-chain-test" ""
                 (lambda (pane)
                   (call! "noop-script")
                   (call! "move-down" pane #:count 3)))"#,
    );
    ed.execute_keymap_command("count-chain-test", Count::typed(1), false);

    let _bid = ed.focused_buffer_id();
    let pane = focused_pane(&ed);
    let host = live_host!(ed);
    let line = host
        .pane_cursor_line(hume_scripting::host::ShownHandle::for_test(pane))
        .expect("pane_cursor_line");
    // Started on line 0, moved down 3 → should be on line 3.
    assert_eq!(
        line.index(),
        3,
        "native count=3 must be preserved in plugin→native chain; got line {line:?}"
    );
}

/// A `call!` to an unknown command raises, like any other caller mistake:
/// the body stops there, so the move after it never runs.
#[test]
fn script_unknown_cmd_raises_and_stops_the_body() {
    let mut ed = editor_from("-[a]>bc\n");

    attach_script(
        &mut ed,
        r#"(define-command! "warn-test" ""
                 (lambda (pane)
                   (call! "move-right" pane)
                   (call! "this-command-does-not-exist")
                   (call! "move-right" pane)))"#,
    );
    ed.execute_keymap_command("warn-test", Count::typed(1), false);

    assert_eq!(state(&ed), "a-[b]>c\n", "only the first move runs");
    let log = ed.state.message_log.format_for_display();
    assert!(
        log.contains("unknown command: this-command-does-not-exist"),
        "got: {log}"
    );
}

// ── Count / extend injection into script command lambdas ─────────────────────
//
// When a script command is triggered from a key binding (not via `:command`),
// `execute_keymap_command` injects `count` and `extend` as leading lambda args
// based on the lambda's declared arity:
//   arity 0 → []
//   arity 1 → [count]
//   arity ≥ 2 or variadic → [count, extend]
// The body then decides what to repeat / extend.

/// A script command called by name receives the `#:count` and `#:extend` of
/// the call in the parameters it declares, as it receives a key's.
#[test]
fn a_script_command_called_with_count_and_extend_receives_them() {
    let mut ed = editor_from("-[a]>bcdefghij\n");

    attach_script(
        &mut ed,
        r#"(define-command! "step-right" ""
             (lambda (pane count extend)
               (call! "move-right" pane #:count count #:extend extend)))
           (define-command! "three-right-extending" ""
             (lambda (pane) (call! "step-right" pane #:count 3 #:extend #t)))"#,
    );

    ed.execute_keymap_command("three-right-extending", Count::UNTYPED, false);
    let view = ed.current_view();
    let primary = view.primary();
    assert_eq!(
        (primary.anchor().offset(), primary.head().offset()),
        (co(0), co(3)),
        "the inner command moves three places and extends from the anchor"
    );
}

/// A `(lambda (pane count extend))` command receives the leading pane, the
/// keymap count, and the extend flag.
#[test]
fn script_lambda_receives_bid_count_and_extend() {
    // 10-char buffer; cursor starts at 0.
    let mut ed = editor_from("-[a]>bcdefghij\n");

    attach_script(
        &mut ed,
        r#"(define-command! "step-right" ""
             (lambda (pane count extend) (call! "move-right" pane #:count count #:extend extend)))"#,
    );

    // Dispatch with count=4: cursor must land at position 4.
    ed.execute_keymap_command("step-right", Count::typed(4), false);
    let idx = ed
        .state
        .panes
        .entries
        .shown(&ed.view.panes, ed.view.focused_pane())
        .view(ed.doc().text())
        .primary()
        .head()
        .offset();
    assert_eq!(
        idx,
        co(4),
        "count=4 must move cursor 4 positions; got {idx:?}"
    );

    ed.execute_keymap_command("step-right", Count::typed(1), false);
    let idx2 = ed
        .state
        .panes
        .entries
        .shown(&ed.view.panes, ed.view.focused_pane())
        .view(ed.doc().text())
        .primary()
        .head()
        .offset();
    assert_eq!(
        idx2,
        co(5),
        "count=1 must advance one more position; got {idx2:?}"
    );
}

/// A `(lambda ())` command ignores injection: no arity-mismatch error.
#[test]
fn script_zero_arity_lambda_ignores_injection() {
    let mut ed = editor_from("-[a]>bc\n");

    // 0-arg lambda: always moves right 1. No `pane` parameter in scope (arity 0
    // means dispatch injects nothing), so the native `move-right` call reads
    // `(focused-pane)` for its own required pane argument instead.
    attach_script(
        &mut ed,
        r#"(define-command! "fixed-right" "" (lambda () (call! "move-right" (focused-pane))))"#,
    );

    // Dispatch with count=5: the 0-arg lambda ignores count, moves exactly 1.
    let before = ed
        .state
        .panes
        .entries
        .shown(&ed.view.panes, ed.view.focused_pane())
        .view(ed.doc().text())
        .primary()
        .head()
        .offset();
    ed.execute_keymap_command("fixed-right", Count::typed(5), false);
    let after = ed
        .state
        .panes
        .entries
        .shown(&ed.view.panes, ed.view.focused_pane())
        .view(ed.doc().text())
        .primary()
        .head()
        .offset();
    assert_eq!(
        after,
        before.shift(1),
        "0-arg lambda must move 1 regardless of count; got {after:?}"
    );
    // No error was reported.
    assert!(
        ed.state
            .message_log
            .entries()
            .all(|e| !matches!(e.severity, hume_core::Severity::Error)),
        "0-arg script command must not produce an error on injection"
    );
}

/// A `(lambda (pane))` command receives only the leading pane: no count, no
/// extend. `pane` is the leading slot at every non-zero arity, so arity 1
/// means "receives pane", never "receives count".
#[test]
fn script_arity_1_lambda_receives_bid_only() {
    let mut ed = editor_from("-[a]>bc\n");

    attach_script(
        &mut ed,
        r#"(define-command! "step-bid-only" ""
             (lambda (pane) (get-buffer-option pane "language") (call! "move-right" pane)))"#,
    );

    // Dispatch with count=5: an arity-1 lambda ignores count (it isn't
    // injected), so the cursor moves exactly 1.
    let before = ed
        .state
        .panes
        .entries
        .shown(&ed.view.panes, ed.view.focused_pane())
        .view(ed.doc().text())
        .primary()
        .head()
        .offset();
    ed.execute_keymap_command("step-bid-only", Count::typed(5), false);
    let after = ed
        .state
        .panes
        .entries
        .shown(&ed.view.panes, ed.view.focused_pane())
        .view(ed.doc().text())
        .primary()
        .head()
        .offset();
    assert_eq!(
        after,
        before.shift(1),
        "arity-1 lambda must ignore count and move exactly 1; got {after:?}"
    );

    // No arity error was produced, and `pane` named a live buffer,
    // since the `get-buffer-option` call above errors on any other value.
    assert!(
        ed.state
            .message_log
            .entries()
            .all(|e| !matches!(e.severity, hume_core::Severity::Error)),
        "arity-1 script command must not produce an error on injection"
    );
}

/// A `(lambda (pane count))` command receives the leading pane and the keymap
/// count, but no extend.
#[test]
fn script_arity_2_lambda_receives_bid_and_count() {
    let mut ed = editor_from("-[a]>bcdefghij\n");

    attach_script(
        &mut ed,
        r#"(define-command! "step-count-only" ""
             (lambda (pane count) (get-buffer-option pane "language") (call! "move-right" pane #:count count)))"#,
    );

    // Dispatch with count=3: cursor must land 3 positions to the right.
    ed.execute_keymap_command("step-count-only", Count::typed(3), false);
    let idx = ed
        .state
        .panes
        .entries
        .shown(&ed.view.panes, ed.view.focused_pane())
        .view(ed.doc().text())
        .primary()
        .head()
        .offset();
    assert_eq!(
        idx,
        co(3),
        "count=3 must move cursor 3 positions; got {idx:?}"
    );

    // No arity error was produced.
    assert!(
        ed.state
            .message_log
            .entries()
            .all(|e| !matches!(e.severity, hume_core::Severity::Error)),
        "arity-2 script command must not produce an error on injection"
    );
}

/// A key bound to a script function runs nothing: a key passes the pane,
/// count and extend, which a function does not take.
#[test]
fn a_key_bound_to_a_script_function_runs_nothing_and_says_why() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bc\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-function! "test/moves" "" (lambda (pane) (call! "move-right" pane)))
           (bind-key! 'normal "M q" "test/moves")"#,
    );
    ed.feed_events([key('M'), key('q')]);
    assert_eq!(state(&ed), "-[a]>bc\n");
    let hint = "'test/moves' is a script function: call it with call!; keys and `:` can't run it";
    assert!(
        ed.state
            .message_log
            .entries()
            .any(|e| e.text.contains(hint)),
        "{:?}",
        ed.state.message_log.entries().collect::<Vec<_>>()
    );
}

/// A command whose lambda takes an optional fourth argument, for a script to
/// pass what a key press would ask for, runs from a key with the keymap's
/// count and no fourth argument.
#[test]
fn a_lambda_with_an_optional_fourth_argument_runs_from_a_key() {
    let mut ed = editor_from("-[a]>bcdefghij\n");

    attach_script(
        &mut ed,
        r#"(define-command! "step-or-jump" ""
             (lambda (pane count extend . choice)
               (call! "move-right" pane #:count (if (null? choice) count (car choice)))))"#,
    );

    ed.execute_keymap_command("step-or-jump", Count::typed(2), false);
    let idx = ed
        .state
        .panes
        .entries
        .shown(&ed.view.panes, ed.view.focused_pane())
        .view(ed.doc().text())
        .primary()
        .head()
        .offset();
    assert_eq!(idx, co(2), "count=2 must move the cursor 2 places");
    assert!(
        ed.state
            .message_log
            .entries()
            .all(|e| !matches!(e.severity, hume_core::Severity::Error)),
        "{:?}",
        ed.state.message_log.entries().collect::<Vec<_>>()
    );
}

/// **Extend-exit via inner native dispatch**: a script command that calls native
/// `(delete)` while Extend mode is active must exit Extend, even though
/// `ScriptBacked.clears_extend` is always `false`.
///
/// The mechanism: `(call! "delete" pane)` routes through `run_command_sync` →
/// `commands::run`, which runs `delete`'s own `step_clear_extend` with
/// `clears_extend=true`.  Mode is still `Extend` when the inner pipeline fires,
/// so it flips to Normal.  The outer script dispatch branch omits
/// `step_clear_extend`: the inner command's meta drives the transition.
#[test]
fn script_call_delete_in_extend_exits_extend_mode() {
    let mut ed = editor_from("-[hell]>o\n");

    attach_script(
        &mut ed,
        r#"(define-command! "wrap-delete" "" (lambda (pane) (call! "delete" pane)))"#,
    );
    ed.state.input.set_extend(true);

    ed.execute_keymap_command("wrap-delete", Count::typed(1), false);

    assert_eq!(
        ed.state.mode(),
        Mode::Normal,
        "script wrapping (call! \"delete\" pane) must exit Extend via inner command's clears_extend"
    );
    // Also confirm the delete actually ran: the selection "hell" must be gone.
    assert_eq!(
        ed.doc().text().to_string(),
        "o\n",
        "inner (call! \"delete\") must have removed the selected text"
    );
}

// ── Dual-path parity tests ────────────────────────────────────────────────────
//
// A native command run through `run_command_sync` must run the same
// bookkeeping cluster (jump list, dot-repeat, paste-session commit) as a
// keypress. These tests assert that
// dispatching the same native command via the keypress path AND via a Scheme
// `(call! …)` wrapper leaves IDENTICAL `BookkeepingSnapshot` state.

/// **Parity: repeatable edit**: `delete` dispatched via a bare keypress vs via
/// Scheme `(call! "delete" pane)`, which names no count either, must produce the
/// same `last_repeatable`.
#[test]
fn parity_delete_bookkeeping_keypress_vs_script() {
    // Path A: keypress.
    let mut ed_key = editor_from("-[f]>oo\n");
    let before_key = snapshot_bookkeeping(&ed_key);
    ed_key.execute_keymap_command("delete", Count::UNTYPED, false);
    let snap_key = snapshot_bookkeeping(&ed_key);

    // Path B: Scheme (call! "delete" pane).
    let mut ed_script = editor_from("-[f]>oo\n");
    attach_script(
        &mut ed_script,
        r#"(define-command! "script-delete" "" (lambda (pane) (call! "delete" pane)))"#,
    );
    let before_script = snapshot_bookkeeping(&ed_script);
    ed_script.execute_keymap_command("script-delete", Count::typed(1), false);
    let snap_script = snapshot_bookkeeping(&ed_script);

    // Pre-conditions: both editors start from identical bookkeeping state.
    assert_eq!(
        before_key, before_script,
        "pre-condition: both editors must start identical"
    );

    // Both paths must produce the same funnel-owned bookkeeping.
    assert_eq!(
        snap_key, snap_script,
        "keypress vs script dispatch of 'delete' must leave identical bookkeeping"
    );
}

/// **Parity: explicit jump command**: `goto-buffer-end` dispatched via keypress vs
/// via Scheme `(call! "goto-buffer-end" pane)` must push the same number of jump entries.
#[test]
fn parity_jump_bookkeeping_keypress_vs_script() {
    let content = "-[l]>ine1\nline2\nline3\nline4\nline5\nline6\nline7\nline8\nline9\nline10\n";

    // Path A: keypress.
    let mut ed_key = editor_from(content);
    ed_key.execute_keymap_command("goto-buffer-end", Count::typed(1), false);
    let snap_key = snapshot_bookkeeping(&ed_key);

    // Path B: Scheme (call! "goto-buffer-end" pane).
    let mut ed_script = editor_from(content);
    attach_script(
        &mut ed_script,
        r#"(define-command! "script-goto-end" "" (lambda (pane) (call! "goto-buffer-end" pane)))"#,
    );
    ed_script.execute_keymap_command("script-goto-end", Count::typed(1), false);
    let snap_script = snapshot_bookkeeping(&ed_script);

    assert_eq!(
        snap_key, snap_script,
        "keypress vs script dispatch of 'goto-buffer-end' must leave identical jump bookkeeping"
    );
}

/// **Parity: script-branch bookkeeping cluster**: a `#:repeatable` ScriptBacked
/// command dispatched through `Editor::dispatch`'s script branch must run the
/// SAME funnel stages as the native `commands::run`.
///
/// The existing parity tests above compare *native-via-keypress* vs
/// *native-via-inner-`(call!)`*; both go through `commands::run`.
/// This test exercises the **script branch's own AFTER stages** (the hand-composed
/// sequence in `mod.rs:dispatch`), which the other tests leave untouched.
///
/// `NativeBody` covers only the body funnel itself (calling a native `fun`
/// outside `run_body`), not a bookkeeping stage present in one pipeline and
/// missing from the other; this test compares the full cluster across both.
///
/// On the script path, `last_repeatable` comes from the `replay::record_change`
/// call around the body of `Editor::dispatch`. A pre-armed paste session is
/// closed by the `step_paste_commit` call in its BEFORE block.
#[test]
fn parity_script_branch_cluster_vs_native() {
    // ── Case 1: repeatable edit — pins the dot-repeat stage ───────────────────
    // Path A: native repeatable edit.
    let mut ed_native = editor_from("-[f]>oo\n");
    ed_native.execute_keymap_command("delete", Count::typed(1), false);
    let snap_native = snapshot_bookkeeping(&ed_native);

    // Path B: a `#:repeatable` script command whose body calls `delete`.
    // Goes through the script branch of `Editor::dispatch` (outer), which
    // must record the change just as the native path does.
    let mut ed_script = editor_from("-[f]>oo\n");
    attach_script(
        &mut ed_script,
        r#"(define-command! "script-del" "" (lambda (pane) (call! "delete" pane)) #:repeatable #t)"#,
    );
    ed_script.execute_keymap_command("script-del", Count::typed(1), false);
    let snap_script = snapshot_bookkeeping(&ed_script);

    // jump_len and paste_session_open must match exactly.
    assert_eq!(
        snap_native.jump_len, snap_script.jump_len,
        "jump-list stage parity"
    );
    assert_eq!(
        snap_native.paste_session_open, snap_script.paste_session_open,
        "paste-session stage parity"
    );
    // Scheme AFTER records `last_repeatable` for the OUTER command name ("script-del"),
    // not the inner "delete" from `call!`. Outer-name-wins preserves the correct
    // semantic so `.` replays the outer script command, not the primitive it wrapped.
    let (s_name, s_count, s_arg) = snap_script
        .last_repeatable
        .as_ref()
        .expect("script branch must record dot-repeat");
    assert_eq!(
        s_name, "script-del",
        "script AFTER must record outer name in last_repeatable"
    );
    let (_, n_count, n_arg) = snap_native
        .last_repeatable
        .expect("native must record dot-repeat");
    assert_eq!(
        (n_count, n_arg.as_ref()),
        (*s_count, s_arg.as_ref()),
        "dot-repeat payload (count, arg) parity"
    );

    // ── Case 2: non-repeatable script command with an open paste session ───────
    // A paste session (`p`) must be committed by `step_paste_commit` in the
    // Scheme BEFORE stage before any non-ring-cycle command runs. Ring-cycle
    // commands (`[`/`]`) are exempt; a plain script command is not.
    let mut ed2 = editor_from("-[a]>bc\n");
    // Seed the kill ring so `p` has something to paste. No stamp is set, but
    // the test harness's clipboard is empty, so smart-paste's bare
    // resolution falls back to the ring head regardless.
    seed_ring(&mut ed2, &["X"]);
    ed2.feed_key(key('p')); // smart-paste-after → resolves ring head, opens paste session
    assert!(
        ed2.state.paste_session.is_some(),
        "pre-condition: paste-after must have opened a paste session"
    );

    // The script command calls no native command: an inner `(call! …)` routes
    // through `commands::run`, which runs its own `step_paste_commit`. A pure
    // Scheme no-op (body returns a value without dispatching) leaves the outer
    // BEFORE stage as the only commit.
    attach_script(
        &mut ed2,
        r#"(define-command! "pure-noop" "" (lambda () (+ 1 0)))"#,
    );
    ed2.execute_keymap_command("pure-noop", Count::typed(1), false);

    assert!(
        ed2.state.open_session().is_none(),
        "step_paste_commit must close the paste session on the script path"
    );
}

/// **Parity: Extend-exit via inner native dispatch**: `delete` from Extend mode
/// dispatched via keypress vs via a Scheme `(call! "delete" pane)` wrapper must both
/// land in `Mode::Normal`. This is the mode-exit parity test that gives the
/// `BookkeepingSnapshot.mode` field its teeth.
///
/// Inner mechanism: `(call! "delete" pane)` routes through `run_command_sync` →
/// `commands::run`, which runs `step_clear_extend` with `delete`'s
/// `clears_extend=true`. Mode is `Extend` when the inner pipeline fires, so both
/// paths exit to Normal.
#[test]
fn parity_extend_exit_keypress_vs_script() {
    // Path A: keypress.
    let mut ed_key = editor_from("-[f]>oo\n");
    ed_key.state.input.set_extend(true);
    ed_key.execute_keymap_command("delete", Count::UNTYPED, false);
    let snap_key = snapshot_bookkeeping(&ed_key);

    // Path B: Scheme (call! "delete" pane).
    let mut ed_script = editor_from("-[f]>oo\n");
    ed_script.state.input.set_extend(true);
    attach_script(
        &mut ed_script,
        r#"(define-command! "script-delete" "" (lambda (pane) (call! "delete" pane)))"#,
    );
    ed_script.execute_keymap_command("script-delete", Count::typed(1), false);
    let snap_script = snapshot_bookkeeping(&ed_script);

    assert_eq!(
        snap_key, snap_script,
        "keypress vs script dispatch of 'delete' from Extend must produce identical bookkeeping (including mode)"
    );
}

/// **Parity: typed-run invalidation from Insert mode**: a motion reached
/// while still in Insert mode must clear a pinned typed run identically via
/// native dispatch and via a Scheme `(call! "move-left" pane)` wrapper.
/// `with_jump` (`jump_list.rs`) is the shared funnel this
/// pins on: every route into a native command (key press, Scheme `call!`, a
/// hook, `run_command_sync`) clears the run identically, so Esc never goes
/// on to select across text a motion moved away from.
#[test]
fn parity_typed_run_invalidation_keypress_vs_script() {
    // Path A: native dispatch while in Insert mode.
    let mut ed_key = editor_from("-[h]>ello\n");
    ed_key.handle_key(key('i'));
    ed_key.handle_key(key('X')); // pins the typed_run
    ed_key.execute_keymap_command("move-left", Count::typed(1), false);
    let snap_key = snapshot_bookkeeping(&ed_key);
    assert!(
        !snap_key.typed_run_open,
        "sanity: native dispatch must clear the pinned typed run"
    );

    // Path B: Scheme (call! "move-left" pane) while in Insert mode.
    let mut ed_script = editor_from("-[h]>ello\n");
    ed_script.handle_key(key('i'));
    ed_script.handle_key(key('X'));
    attach_script(
        &mut ed_script,
        r#"(define-command! "script-move-left" "" (lambda (pane) (call! "move-left" pane)))"#,
    );
    ed_script.execute_keymap_command("script-move-left", Count::typed(1), false);
    let snap_script = snapshot_bookkeeping(&ed_script);

    assert_eq!(
        snap_key, snap_script,
        "keypress vs script dispatch of a motion from Insert mode must clear the typed run identically"
    );
}

// ── In-Scheme plugin dispatch (core goal) ─────────────────────────────────────
//
// Plugin commands are applied directly on the script call stack via (apply proc args).
// A state read after (call! plugin-cmd) within the SAME body reflects the plugin's
// side-effects immediately.

/// **Core goal**: a plugin command that calls another plugin command can observe
/// the inner command's effect via a state read in the same body.
///
/// `inner-move` is applied inline, in the run that called it, so the cursor
/// is on line 2 by the time `(pane-cursor-line pane)` is evaluated → the
/// `(when …)` branch fires → second move-down → line 3.
///
/// This depends on `call!` applying a script command's procedure itself
/// rather than passing the name to `%call-native!`.
#[test]
fn plugin_calls_plugin_cursor_read_is_live() {
    // "-[a]>\nb\nc\n", cursor on line 1.
    let mut ed = editor_from("-[a]>\nb\nc\n");

    // inner-move: plugin command that wraps a single move-down.
    // outer-cmd: calls inner-move (plugin→plugin), reads cursor, conditionally
    //   moves down again if cursor advanced past line 1.
    attach_script(
        &mut ed,
        r#"(define-command! "inner-move" ""
                 (lambda () (call! "move-down" (focused-pane))))
               (define-command! "outer-cmd" ""
                 (lambda (pane)
                   (call! "inner-move")
                   (when (> (pane-cursor-line pane) 0)
                     (call! "move-down" pane))))"#,
    );
    ed.execute_keymap_command("outer-cmd", Count::typed(1), false);

    // Inline: inner-move ran synchronously (line 2 during eval), branch fired → line 3.
    assert_eq!(
        state(&ed),
        "a\nb\n-[c]>\n",
        "plugin→plugin inline dispatch: cursor must be on line 3 (branch fired on live read); \
         deferral regression leaves it on line 2"
    );
}

/// `define-command!` stores each proc on the host inline during eval, owned
/// by the user at init's top level.
///
/// That proc is what `%enter-call-target!` reads to decide whether to apply
/// a command inline in Scheme, so this is the precondition for all in-script
/// dispatch tests.
#[test]
fn procs_recorded_after_define_command() {
    let mut host = bare_host(&Dirs::none());
    let mut mock = MockHost::new();
    host.eval_source(
        r#"(define-command! "ping" "" (lambda () #t))
               (define-command! "pong" "" (lambda () #t))"#,
        &mut mock,
    )
    .expect("define-command! must succeed");

    for name in ["ping", "pong"] {
        assert!(
            matches!(
                defined_command(&mock, name),
                Some(hume_scripting::CommandProc::Mappable(_))
            ),
            "{name} must be stored as a mappable proc"
        );
        let owner = host
            .eval_source_for_value(&format!(r#"(command-plugin "{name}")"#), &mut mock)
            .map(|owner| host.read_for_test(&owner));
        assert!(
            matches!(&owner, Ok(hume_scripting::ScriptValue::String(s)) if s == "user"),
            "{name} must be owned by the user; got {owner:?}"
        );
    }
    assert!(
        defined_command(&mock, "move-right").is_none(),
        "a native command has no script proc"
    );
}

/// A native command has no pane to run on while the config loads, so a
/// top-level `(call! "move-right")` in init.scm raises naming it: the file
/// stops there, the command does not run, and a line after it is not
/// applied.
#[test]
fn native_call_bang_at_init_top_level_raises_naming_the_command() {
    let mut ed = editor_from("-[a]>bc\n");

    let mut host = bare_host(&Dirs::none());

    let mut init_host = EditorHostImpl::new(&mut ed.state, &mut ed.view);
    let err = host
        .eval_source(
            r#"(call! "move-right")
               (set-option! "prompt-history-levels" 77)"#,
            &mut init_host,
        )
        .expect_err("a native call! while the config loads raises");

    assert!(
        err.contains("'move-right' can't run while loading config"),
        "got: {err}"
    );
    assert_ne!(ed.state.settings.prompt_history_levels.get(), 77);
    assert_eq!(state(&ed), "-[a]>bc\n");
}

/// A script command run by a key takes the `"<reg>` typed before that key
/// for the `call!`s in its body that name no register.
#[test]
fn a_script_command_takes_the_register_typed_before_its_key() {
    let mut ed = editor_from("-[hello]>\n");
    attach_script(
        &mut ed,
        r#"(define-command! "yank-it" ""
                 (lambda (pane) (call! "yank" pane)))"#,
    );
    bind_z(&mut ed, "yank-it");
    ed.feed_keys([key('"'), key('0'), key('Z')]);
    assert_eq!(reg(&ed, '0'), &["hello"]);
}

/// Binds `Z` to the script command `name`.
fn bind_z(ed: &mut Editor, name: &str) {
    ed.state.config.keymap.bind(
        hume_core::BindMode::Normal,
        &[key('Z')],
        name.into(),
        hume_core::ConfigOrigin::User,
    );
}

/// The `"<reg>` typed before a script command's key reaches a `call!` made
/// from the callback of a read the command opens.
#[test]
fn a_register_reaches_the_callback_of_a_read_its_command_opens() {
    let mut ed = editor_from("-[hello]>\n");
    attach_script(
        &mut ed,
        r#"(define-command! "yank-on-char" ""
                 (lambda (pane) (on-next-char! (lambda (c) (call! "yank" pane)))))"#,
    );
    bind_z(&mut ed, "yank-on-char");
    ed.feed_events([key('"'), key('0'), key('Z'), key('x')]);
    assert_eq!(reg(&ed, '0'), &["hello"]);
}

/// The `"<reg>` typed before a script command's key reaches a `call!` made
/// from the callback of a prompt the command opens.
#[test]
fn a_register_reaches_the_callback_of_a_prompt_its_command_opens() {
    let mut ed = editor_from("-[hello]>\n");
    attach_script(
        &mut ed,
        r#"(define-command! "yank-on-answer" ""
                 (lambda (pane) (prompt-show! pane "x: " (lambda (text) (call! "yank" pane)))))"#,
    );
    bind_z(&mut ed, "yank-on-answer");
    ed.feed_events([key('"'), key('0'), key('Z'), key_enter()]);
    assert_eq!(reg(&ed, '0'), &["hello"]);
}

/// The `"<reg>` typed before `.` reaches a `call!` the replayed command's
/// read callback makes.
#[test]
fn a_register_typed_before_dot_reaches_a_replayed_read_callback() {
    let mut ed = editor_from("-[a]>bc\n");
    attach_script(
        &mut ed,
        r#"(define-command! "delete-on-char" ""
                 (lambda (pane) (on-next-char! (lambda (c) (call! "delete" pane))))
                 #:repeatable #t)"#,
    );
    bind_z(&mut ed, "delete-on-char");
    ed.feed_events([key('Z'), key('x')]);
    assert_eq!(state(&ed), "-[b]>c\n", "setup: the live run deletes");
    ed.feed_events([key('"'), key('1'), key('.')]);
    assert_eq!(state(&ed), "-[c]>\n", "setup: the replay deletes");
    assert_eq!(reg(&ed, '1'), &["b"]);
}

/// During `.`, a picker's keymap binding runs without the register typed
/// before `.`, as it runs live without the one typed before its command.
#[test]
fn a_replayed_picker_binding_runs_without_the_register() {
    let mut ed = editor_from("-[a]>bc\n");
    attach_script(
        &mut ed,
        r#"(define-command! "delete-on-pick" ""
                 (lambda (pane)
                   (picker-show! pane (list (cons "x" "X"))
                     (hashmap (make-default-comparator)
                       "enter" (lambda (p token) (picker-close! token) (call! "delete" pane)))))
                 #:repeatable #t)"#,
    );
    bind_z(&mut ed, "delete-on-pick");
    ed.feed_events([key('"'), key('0'), key('Z'), key_enter()]);
    assert_eq!(state(&ed), "-[b]>c\n", "setup: the live run deletes");
    assert_eq!(
        ed.state.kill_ring.head(),
        Some(&ps(&["a"])),
        "setup: live, the binding's delete goes to the kill ring"
    );
    ed.feed_events([key('"'), key('1'), key('.')]);
    assert_eq!(state(&ed), "-[c]>\n", "setup: the replay deletes");
    assert_eq!(ed.state.kill_ring.head(), Some(&ps(&["b"])));
}

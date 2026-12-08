//! misc.rs: everything left: extend-mode exit rules, undo grouping, line text objects, typed-command arity, and case transforms.

use super::super::*;
use hume_core::Count;
use hume_platform::dirs::Dirs;
use pretty_assertions::assert_eq;

// ── Extend mode exits after selection-consuming edits ────────────────────────
//
// Mirrors Vim visual-mode: any operator on a visual selection returns to Normal.
// Yank is the deliberate exception: it is non-destructive and preserves the
// selection (Helix-like).

#[test]
fn extend_exits_after_delete() {
    let mut ed = editor_from("-[hell]>o\n");
    ed.state.input.set_extend(true);
    ed.handle_key(key('d'));
    assert_eq!(ed.state.mode(), Mode::Normal, "delete exits Extend");
}

#[test]
fn extend_exits_after_replace() {
    let mut ed = editor_from("-[hell]>o\n");
    ed.state.input.set_extend(true);
    ed.handle_key(key('r'));
    ed.handle_key(key('x')); // replacement char completes replace
    assert_eq!(ed.state.mode(), Mode::Normal, "replace exits Extend");
}

#[test]
fn extend_exits_after_paste() {
    // Pre-populate a register so paste does real work.
    let mut ed = editor_from("-[h]>ello\n");
    ed.handle_key(key('y')); // yank "h" into ring
    ed.state.input.set_extend(true);
    ed.handle_key(key('p')); // smart-paste-after
    assert_eq!(ed.state.mode(), Mode::Normal, "paste exits Extend");
}

#[test]
fn extend_preserved_after_yank() {
    // Yank must NOT exit Extend: it is non-destructive and the selection stays live.
    let mut ed = editor_from("-[hell]>o\n");
    ed.state.input.set_extend(true);
    ed.handle_key(key('y'));
    assert_eq!(ed.state.mode(), Mode::Extend, "yank preserves Extend");
}

/// `toggle-extend` reached from a non-`Base` mode layer (a hook, timer, or
/// async callback calling `(call! "toggle-extend" bid)` while Insert is open,
/// unreachable via a key, since there's no `e` binding in the Insert
/// keymap) must not arm Extend on `Base` invisibly. `set_extend` itself
/// "does not gate on the current mode layer" and always writes `Base`'s
/// flag directly, so without `cmd_toggle_extend`'s own guard, Esc out of
/// Insert would land in Extend instead of Normal.
#[test]
fn toggle_extend_from_insert_is_a_no_op() {
    use crate::editor::commands::cmd_toggle_extend;
    use hume_ops::MotionMode;

    let mut ed = editor_from("-[h]>ello\n");
    ed.handle_key(key('i'));
    assert_eq!(ed.state.mode(), Mode::Insert, "sanity: Insert is open");

    let fp = FocusedPane::current(&ed.view);
    cmd_toggle_extend(
        &mut ed.state,
        &mut ed.view,
        fp,
        Count::UNTYPED,
        MotionMode::Move,
    )
    .unwrap();

    ed.handle_key(key_esc());
    assert_eq!(
        ed.state.mode(),
        Mode::Normal,
        "toggle-extend from Insert must not arm Extend on Base"
    );
}

/// A sticky popup shown from Normal must close when the user toggles into
/// Extend. The deleted `on-mode-change` hook (`helpers.scm`) covered every mode
/// transition; `push_mode_layer`'s own `clear_popups()` call replaced it for
/// every transition that goes through `push_mode_layer`, except
/// Normal↔Extend, which never does, since both share the same `Base` mode
/// layer.
#[test]
fn toggle_extend_closes_a_sticky_popup_shown_from_normal() {
    use crate::editor::commands::cmd_toggle_extend;
    use crate::editor::host_impl::EditorHostImpl;
    use hume_ops::MotionMode;
    use hume_scripting::host::UiHost;

    let mut ed = editor_from("-[h]>ello\n");
    let pane = focused_pane(&ed);
    let mut host = EditorHostImpl::new(&mut ed.state, &mut ed.view);
    host.show_popup(
        hume_scripting::host::FocusedHandle::for_test(pane),
        "hi".to_string(),
        hume_scripting::host::PopupKind::Sticky,
        hume_core::PopupLayout::Cursor,
        None,
    )
    .unwrap();
    assert!(ed.state.input.popup().is_some(), "sanity: popup open");

    let fp = FocusedPane::current(&ed.view);
    cmd_toggle_extend(
        &mut ed.state,
        &mut ed.view,
        fp,
        Count::UNTYPED,
        MotionMode::Move,
    )
    .unwrap();

    assert_eq!(
        ed.state.mode(),
        Mode::Extend,
        "sanity: the toggle actually flipped"
    );
    assert!(
        ed.state.input.popup().is_none(),
        "the popup must close on the Normal\u{2192}Extend transition"
    );
}

// ── `o`/`O` undo grouping ─────────────────────────────────────────────────────

/// `o` must group the structural newline insertion and the subsequent insert
/// session into one undo step. As a separate `apply_edit` revision, `u`
/// would only undo the typed text and leave behind an empty line.
#[test]
fn o_groups_newline_and_insert_session_into_one_undo_step() {
    let mut ed = editor_from("-[h]>ello\n");

    ed.handle_key(key('o'));
    assert_eq!(ed.state.mode(), Mode::Insert);

    ed.handle_key(key('w'));
    ed.handle_key(key('o'));
    ed.handle_key(key('r'));
    ed.handle_key(key('l'));
    ed.handle_key(key('d'));

    ed.handle_key(key_esc());
    assert_eq!(ed.doc().text().to_string(), "hello\nworld\n");

    ed.handle_key(key('u'));
    assert_eq!(state(&ed), "-[h]>ello\n");
    assert!(!ed.doc().can_undo());
}

/// Same undo-grouping invariant for `O` (open line above).
#[test]
fn capital_o_groups_newline_and_insert_session_into_one_undo_step() {
    let mut ed = editor_from("foo\n-[b]>ar\n");

    ed.handle_key(key('O'));
    assert_eq!(ed.state.mode(), Mode::Insert);

    ed.handle_key(key('n'));
    ed.handle_key(key('e'));
    ed.handle_key(key('w'));

    ed.handle_key(key_esc());
    assert_eq!(ed.doc().text().to_string(), "foo\nnew\nbar\n");

    ed.handle_key(key('u'));
    assert_eq!(state(&ed), "foo\n-[b]>ar\n");
    assert!(!ed.doc().can_undo());
}

// ── Plain insert session groups all chars into one undo step ──────────────

/// `i` with a non-collapsed selection must collapse to the start of the
/// selection and enter Insert; it must NOT replace the selected text.
#[test]
fn i_collapses_selection_to_start() {
    let mut ed = editor_from("-[hell]>o\n");
    ed.handle_key(key('i'));

    assert_eq!(ed.state.mode(), Mode::Insert);
    // Cursor collapsed to 'h', nothing deleted.
    assert_eq!(state(&ed), "-[h]>ello\n");
    assert_eq!(ed.doc().text().to_string(), "hello\n");
}

/// `i` + typing + `Esc` must commit as one undo step, just like `c`. A single
/// `u` should restore the original buffer, not leave partial edits behind.
#[test]
fn i_groups_insert_session_into_one_undo_step() {
    let mut ed = editor_from("-[h]>ello\n");

    ed.handle_key(key('i'));
    assert_eq!(ed.state.mode(), Mode::Insert);

    ed.handle_key(key('X'));
    ed.handle_key(key('Y'));

    ed.handle_key(key_esc());
    assert_eq!(ed.state.mode(), Mode::Normal);
    assert_eq!(ed.doc().text().to_string(), "XYhello\n");

    // One undo restores the original state completely.
    ed.handle_key(key('u'));
    assert_eq!(state(&ed), "-[h]>ello\n");

    // Only one revision was recorded.
    assert!(!ed.doc().can_undo());
}

// ── Line text objects (mil / mal) ─────────────────────────────────────────────

#[test]
fn mil_selects_line_content_excluding_newline() {
    let mut ed = editor_from("hell-[o]> world\nsecond\n");
    ed.handle_key(key('m'));
    ed.handle_key(key('i'));
    ed.handle_key(key('l'));
    assert_eq!(state(&ed), "-[hello world]>\nsecond\n");
}

#[test]
fn mal_selects_line_including_newline() {
    let mut ed = editor_from("hell-[o]> world\nsecond\n");
    ed.handle_key(key('m'));
    ed.handle_key(key('a'));
    ed.handle_key(key('l'));
    assert_eq!(state(&ed), "-[hello world\n]>second\n");
}

#[test]
fn mil_on_empty_line_is_noop() {
    // An empty line has no content, so selection should not change.
    let mut ed = editor_from("foo\n-[\n]>bar\n");
    ed.handle_key(key('m'));
    ed.handle_key(key('i'));
    ed.handle_key(key('l'));
    assert_eq!(state(&ed), "foo\n-[\n]>bar\n");
}

// ── Typed-command arity rule for Steel commands ───────────────────────────

/// Wire up a Steel *typed* command and return the editor + scripting host
/// ready for use.
///
/// Uses `EditorHostImpl` so `define-typed-command!` registers the command
/// directly into the editor's `CommandRegistry` inline. The `arity` /
/// `is_variadic` override re-registers with explicit values (useful when the
/// test arity differs from what Steel infers).
fn setup_typed_arity_test(src: &str, name: &str, arity: u16, is_variadic: bool) -> Editor {
    use crate::editor::registry::{ArgExpansion, TypedBody, TypedCommand};
    use hume_scripting::ScriptingHost;

    let mut ed = editor_from("-[a]>b\n");
    let mut host = ScriptingHost::for_testing(&Dirs::none());
    {
        let mut init_host = init_host!(ed);
        host.eval_source(src, &mut init_host).unwrap();
    }
    let Some(hume_scripting::CommandProc::Typed(proc)) = ed.state.config.registry.script_proc(name)
    else {
        panic!("`src` must define the typed command '{name}'");
    };
    // Override arity/is_variadic so typed dispatch uses the test-supplied values.
    ed.state
        .config
        .registry
        .register_typed(TypedCommand {
            name: name.to_owned().into(),
            doc: std::borrow::Cow::Borrowed(""),
            aliases: &[],
            body: TypedBody::Script(hume_scripting::ScriptTypedCmdBody {
                arity,
                is_variadic,
                inline_output: false,
                proc,
            }),
            completer: None,
            arg_expansion: ArgExpansion::Paths,
        })
        .expect("a valid typed command name");
    ed.scripting = Some(host);
    ed
}

/// Types `:{line}<Enter>`.
fn type_command_line(ed: &mut Editor, line: &str) {
    ed.handle_key(key(':'));
    for ch in line.chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());
}

fn logged(ed: &Editor, text: &str) -> bool {
    ed.state
        .message_log
        .entries()
        .any(|e| e.severity == Severity::Error && e.text == text)
}

/// arity-1 (`bid` alone): the lambda declares no `arg`, so a typed argument is
/// an error and the body does not run. Without an argument the body runs.
#[test]
fn typed_arity_1_rejects_an_argument() {
    let mut ed = setup_typed_arity_test(
        r#"(define-typed-command! "move-cmd" "" (lambda (bid) (call! "move-right" bid)))"#,
        "move-cmd",
        1,
        false,
    );

    let before = state(&ed);
    type_command_line(&mut ed, "move-cmd extra");
    assert_eq!(state(&ed), before, "the body must not run");
    assert!(logged(&ed, "`:move-cmd` takes no argument"));

    type_command_line(&mut ed, "move-cmd");
    assert_ne!(state(&ed), before, "no argument: the body runs");
}

/// arity-0 declares neither `pane` nor `arg`, so it rejects an argument too.
#[test]
fn typed_arity_0_rejects_an_argument() {
    let mut ed = setup_typed_arity_test(
        r#"(define-typed-command! "move-cmd" "" (lambda () (call! "move-right" (focused-pane))))"#,
        "move-cmd",
        0,
        false,
    );

    let before = state(&ed);
    type_command_line(&mut ed, "move-cmd extra");
    assert_eq!(state(&ed), before, "the body must not run");
    assert!(logged(&ed, "`:move-cmd` takes no argument"));
}

/// A lambda without a `force` parameter rejects `!`, whether it takes an
/// argument or not.
#[test]
fn typed_arity_below_3_rejects_bang() {
    for (arity, lambda) in [
        (1, "(lambda (bid) (call! \"move-right\" bid))"),
        (2, "(lambda (bid x) (call! \"move-right\" bid))"),
    ] {
        let mut ed = setup_typed_arity_test(
            &format!(r#"(define-typed-command! "move-cmd" "" {lambda})"#),
            "move-cmd",
            arity,
            false,
        );

        let before = state(&ed);
        type_command_line(&mut ed, "move-cmd!");
        assert_eq!(state(&ed), before, "arity {arity}: the body must not run");
        assert!(
            logged(&ed, "`:move-cmd` takes no `!`"),
            "arity {arity}: error logged"
        );
    }
}

/// A variadic lambda declares no fixed parameter list, so it receives the
/// argument and `!` both.
#[test]
fn typed_variadic_lambda_accepts_argument_and_bang() {
    let mut ed = setup_typed_arity_test(
        r#"(define-typed-command! "echo-cmd" ""
             (lambda (bid . rest) (when (and (string? (car rest)) (cadr rest)) (call! (car rest) bid))))"#,
        "echo-cmd",
        1,
        true,
    );

    let before = state(&ed);
    type_command_line(&mut ed, "echo-cmd! move-right");
    assert_ne!(state(&ed), before, "the variadic lambda got arg and force");
}

/// arity-2 (`bid arg`): the typed arg reaches the lambda as `StringV`, queued
/// as a command name via `call!`, which runs `move-right`.
/// The cursor moving shows the arg was forwarded.
#[test]
fn typed_arity_rule_forwards_string_arg_to_arity_2() {
    let mut ed = setup_typed_arity_test(
        r#"(define-typed-command! "echo-cmd" "" (lambda (bid x) (when (string? x) (call! x bid))))"#,
        "echo-cmd",
        2,
        false,
    );

    let before = state(&ed);
    // `:echo-cmd move-right<Enter>`: arity-2 rule passes "move-right" as StringV.
    ed.handle_key(key(':'));
    for ch in "echo-cmd move-right".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());

    assert_ne!(
        state(&ed),
        before,
        "arity-2 rule must forward arg as StringV; cursor must have moved"
    );
}

/// arity-2 + no arg: the rule passes `#f` (Scheme's spelling of "no argument
/// typed"), not a sentinel string or a fabricated count. A string-type lambda
/// that checks `(string? x)` gets a boolean, fails the check, and does
/// nothing; cursor stays put.
#[test]
fn typed_arity_rule_passes_false_when_no_arg() {
    let mut ed = setup_typed_arity_test(
        r#"(define-typed-command! "echo-cmd" "" (lambda (bid x) (when (string? x) (call! x bid))))"#,
        "echo-cmd",
        2,
        false,
    );

    let before = state(&ed);
    // `:echo-cmd<Enter>`: no arg → arity-2 rule passes #f; string guard rejects it.
    ed.handle_key(key(':'));
    for ch in "echo-cmd".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());

    assert_eq!(
        state(&ed),
        before,
        "arity-2 with no arg must not crash or move cursor"
    );
}

/// arity-3 (`bid arg force`, the most a typed command can receive): both
/// values reach the lambda: the arg as `StringV`, `!` as `#t`.
#[test]
fn typed_arity_rule_forwards_arg_and_force_to_arity_3() {
    let mut ed = setup_typed_arity_test(
        r#"(define-typed-command! "echo-cmd" ""
             (lambda (bid x force) (when (and (string? x) force) (call! x bid))))"#,
        "echo-cmd",
        3,
        false,
    );

    let before = state(&ed);
    // `:echo-cmd! move-right<Enter>`: force=#t only when `!` is appended.
    ed.handle_key(key(':'));
    for ch in "echo-cmd! move-right".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());

    assert_ne!(
        state(&ed),
        before,
        "arity-3 rule must forward both arg and force; cursor must have moved"
    );
}

/// arity-4 (more than a typed command can supply): the rule reports an error
/// and never invokes the command. Cursor stays; error is logged. The command
/// needs no real lambda; the early return fires before call_script_cmd.
#[test]
fn typed_arity_rule_errors_on_arity_4() {
    use crate::editor::registry::{ArgExpansion, TypedBody, TypedCommand};

    let mut ed = editor_from("-[a]>b\n");
    ed.state
        .config
        .registry
        .register_typed(TypedCommand {
            name: "needs-four".to_owned().into(),
            doc: std::borrow::Cow::Borrowed(""),
            aliases: &[],
            body: TypedBody::Script(hume_scripting::ScriptTypedCmdBody {
                arity: 4,
                is_variadic: false,
                inline_output: false,
                proc: hume_scripting::TypedProc::for_test(),
            }),
            completer: None,
            arg_expansion: ArgExpansion::Paths,
        })
        .expect("a valid typed command name");

    let before = state(&ed);
    // `:needs-four<Enter>`: arity-4 command, typed dispatch supplies at most 3.
    ed.handle_key(key(':'));
    for ch in "needs-four".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());

    assert_eq!(
        state(&ed),
        before,
        "arity rule must not dispatch the command"
    );
    assert!(
        ed.state
            .message_log
            .entries()
            .any(|e| e.text.contains("supplies at most 3")),
        "arity rule must log a user-facing error"
    );
}

// ── Extend-trie character-command sequence cleanup ───────────────────────────

/// A multi-key sequence bound in sticky-Extend mode to a command that reads
/// a character must clear the pending sequence once the
/// sequence resolves. A prefix key (`g`) left pending would make
/// the next ordinary keystroke walk the trie as `[g, <key>]`, swallowing it.
#[test]
fn extend_trie_character_command_sequence_clears_pending_keys() {
    use hume_core::BindMode;

    let mut ed = editor_from("-[h]>ello\n");
    ed.state.input.set_extend(true);

    ed.state.config.keymap.bind(
        BindMode::Extend,
        &[key('g'), key('r')],
        "find-forward".into(),
        false,
        hume_core::ConfigOrigin::User,
    );
    // A plain leaf on `x`, distinct from the `g`-prefixed sequence, so a
    // leftover `g` prefix would make this unreachable (NoMatch) instead of
    // executing it.
    ed.state.config.keymap.bind(
        BindMode::Extend,
        &[key('x')],
        "delete-char-forward".into(),
        false,
        hume_core::ConfigOrigin::User,
    );

    ed.handle_key(key('g'));
    assert_eq!(
        ed.state.pending.keys(),
        [key('g')],
        "sanity: 'g' commits as an interior prefix key"
    );

    ed.handle_key(key('r'));
    assert!(
        ed.state.pending.keys().is_empty(),
        "the completed sequence must clear the pending keys"
    );
    assert!(
        reading_char(&ed),
        "sanity: find-forward waits for its character"
    );

    // Any character completes it.
    ed.handle_key(key('z'));
    assert!(!reading_char(&ed));

    // With the pending keys correctly cleared, this reaches the `x` leaf and
    // deletes the char under the cursor.
    ed.handle_key(key('x'));
    assert_eq!(
        ed.doc().text().to_string(),
        "ello\n",
        "'x' must delete the char under the cursor, not get swallowed by a stale 'g' prefix"
    );
}

// ── G L / G U / G C case-transform keypath ───────────────────────────────────

#[test]
fn g_shift_l_lowercases_selection() {
    let mut ed = editor_from("-[HELLO]> world\n");
    ed.feed_keys([key('G'), key('L')]);
    assert_eq!(state(&ed), "-[hello]> world\n");
}

#[test]
fn g_shift_u_uppercases_selection() {
    let mut ed = editor_from("-[hello]> world\n");
    ed.feed_keys([key('G'), key('U')]);
    assert_eq!(state(&ed), "-[HELLO]> world\n");
}

#[test]
fn g_shift_c_capitalizes_words_in_selection() {
    let mut ed = editor_from("-[hELLO wORLD]>\n");
    ed.feed_keys([key('G'), key('C')]);
    assert_eq!(state(&ed), "-[Hello World]>\n");
}

#[test]
fn g_shift_l_dot_repeats() {
    // Confirms the full keymap-dispatch path (not just the pure op) stamps
    // make-text-lowercase as repeatable.
    let mut ed = editor_from("-[HELLO]>\nWORLD\n");
    ed.feed_keys([key('G'), key('L')]); // "hello"
    ed.feed_key(key('j')); // move to line 2
    ed.feed_key(key('x')); // select the whole line ("WORLD\n")
    ed.feed_key(key('.')); // replay make-text-lowercase
    assert_eq!(state(&ed), "hello\n-[world\n]>");
}

// ── `>` / `<` indent / unindent ─────────────────────────────────────────────

#[test]
fn angle_bracket_indents_and_unindents() {
    // Default settings: indent-style=hard, indent-width=4.
    let mut ed = editor_from("-[f]>oo\n");
    ed.handle_key(key('>'));
    assert_eq!(state(&ed), "\t-[f]>oo\n");
    ed.handle_key(key('<'));
    assert_eq!(state(&ed), "-[f]>oo\n");
}

/// A count reaches the pure op (proving the keymap→`EditorCmd` count plumbing
/// works for `indent`, same as `cmd_align_selections`), and the whole `3>`
/// composes into a single undo step rather than three.
#[test]
fn three_indent_is_one_undo_step() {
    let mut ed = editor_from("-[f]>oo\n");
    ed.feed_keys([key('3'), key('>')]);
    assert_eq!(state(&ed), "\t\t\t-[f]>oo\n");

    ed.handle_key(key('u'));
    assert_eq!(state(&ed), "-[f]>oo\n");
    assert!(!ed.doc().can_undo());
}

/// `d` that removes nothing (a cursor on the structural `\n` of a line with
/// text) leaves its register as it was.
#[test]
fn d_that_removes_nothing_writes_no_register() {
    let mut ed = editor_from("-[a]>b\n");
    for k in ['"', '5', 'd', 'l'] {
        ed.handle_key(key(k));
    }
    assert_eq!(
        state(&ed),
        "b-[\n]>",
        "pre-condition: cursor on the final \\n"
    );
    assert_eq!(
        reg(&ed, '5'),
        vec!["a"],
        "pre-condition: the first d wrote '5'"
    );
    for k in ['"', '5', 'd'] {
        ed.handle_key(key(k));
    }
    assert_eq!(state(&ed), "b-[\n]>");
    assert_eq!(reg(&ed, '5'), vec!["a"]);
}

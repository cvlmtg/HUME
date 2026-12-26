//! `bind-key!`, `load-plugin!` path resolution, `configure-statusline!`,
//! `command-plugin` and `define-command!` tests.

use super::*;

// ── bind-key! ─────────────────────────────────────────────────────────────

#[test]
fn bind_key_queues_bind_effect() {
    let mut h = host();
    let mut mock = MockHost::new();

    let effects = h
        .eval_source("(bind-key! 'normal \"z\" \"move-right\")", &mut mock)
        .unwrap();

    use hume_scripting::CanonicalKey;
    use termina::event::{KeyCode, KeyEvent};
    let z_key = CanonicalKey::from(KeyEvent::from(KeyCode::Char('z')));
    assert!(
        matches!(
            effects.as_slice(),
            [Effect::BindKey { mode: BindMode::Normal, keys, cmd, keymap: hume_scripting::host::KeymapTarget::Global, .. }]
                if keys.as_slice() == [z_key] && cmd == "move-right"
        ),
        "expected one Effect::BindKey for 'z' → move-right; got: {effects:?}"
    );
}

#[test]
fn bind_key_multi_key_sequence_queues_full_sequence() {
    let mut h = host();
    let mut mock = MockHost::new();

    let effects = h
        .eval_source("(bind-key! 'normal \"g h\" \"move-right\")", &mut mock)
        .unwrap();

    use hume_scripting::CanonicalKey;
    use termina::event::{KeyCode, KeyEvent};
    let g_key = CanonicalKey::from(KeyEvent::from(KeyCode::Char('g')));
    let h_key = CanonicalKey::from(KeyEvent::from(KeyCode::Char('h')));
    assert!(
        matches!(
            effects.as_slice(),
            [Effect::BindKey { keys, cmd, .. }]
                if keys.as_slice() == [g_key, h_key] && cmd == "move-right"
        ),
        "the whole 'g h' sequence must reach the effect; got: {effects:?}"
    );
}

#[test]
fn bind_key_invalid_mode_errors() {
    let mut h = host();
    let mut mock = MockHost::new();

    let err = h
        .eval_source("(bind-key! 'visual \"f\" \"cmd\")", &mut mock)
        .unwrap_err();
    assert!(err.contains("mode"), "got: {err}");
}

#[test]
fn bind_key_invalid_key_sequence_errors() {
    let mut h = host();
    let mut mock = MockHost::new();

    let err = h
        .eval_source("(bind-key! 'normal \"boguskey\" \"cmd\")", &mut mock)
        .unwrap_err();
    assert_eq!(
        err,
        "unrecognised key name 'boguskey'\nsource:1:1\n(bind-key! 'normal \"boguskey\" \"cmd\")"
    );
}

// ── load-plugin! path resolution ────────────────────────────────────────────

#[test]
fn load_plugin_missing_plugin_declared_not_loaded() {
    let mut h = host();
    let mut mock = MockHost::new();

    // Eval #1: declare an absent plugin.
    h.eval_source("(load-plugin! \"user/nonexistent-repo\")", &mut mock)
        .unwrap();

    // Persistence check: the host field should contain the declared name even
    // before eval #2, read directly from the host.
    assert!(
        h.declared_plugins()
            .iter()
            .any(|d| d.eq_ignore_ascii_case("user/nonexistent-repo")),
        "declared plugins do not contain the declared name: {:?}",
        h.declared_plugins(),
    );

    // Eval #2 (separate eval, mimicking PLUM command-time read): verify the
    // (declared-plugins) builtin sees persisted data across the eval boundary.
    h.eval_source(
        r#"(if (member "user/nonexistent-repo" (declared-plugins))
               (log! 'info "PERSISTED")
               (log! 'info "MISSING"))"#,
        &mut mock,
    )
    .unwrap();
    assert!(
        h.peek_pending_messages()
            .iter()
            .any(|(_, msg)| msg == "PERSISTED"),
        "(declared-plugins) did not see persisted name across eval boundary; messages: {:?}",
        h.peek_pending_messages(),
    );
}

#[test]
fn load_plugin_malformed_name_errors() {
    let mut h = host();
    let mut mock = MockHost::new();

    let err = h
        .eval_source("(load-plugin! \"just-a-name\")", &mut mock)
        .unwrap_err();
    assert!(!err.is_empty(), "expected error for malformed plugin name");
}

/// `(declared-plugins)` must include `core:*` names. PLUM's
/// never-install-core filter lives in Scheme (`plum/missing-plugins`), not in
/// this builtin. No runtime dir is set, so the declare's own disk-resolution
/// logs an absent-core error and no-ops the activation, but the plugin
/// is recorded unconditionally before that check runs (see `declare_plugin`),
/// which is exactly the persistence this test locks in.
#[test]
fn declared_plugins_includes_core_plugins() {
    let mut h = host();
    let mut mock = MockHost::new();

    h.eval_source(
        r#"(declare-plugin! "core:lsp" #:events '(on-lsp-attach))"#,
        &mut mock,
    )
    .unwrap();

    assert!(
        h.declared_plugins()
            .iter()
            .any(|d| d.eq_ignore_ascii_case("core:lsp")),
        "declared plugins do not contain the declared core plugin: {:?}",
        h.declared_plugins(),
    );

    h.eval_source(
        r#"(if (member "core:lsp" (declared-plugins))
               (log! 'info "PERSISTED")
               (log! 'info "MISSING"))"#,
        &mut mock,
    )
    .unwrap();
    assert!(
        h.peek_pending_messages()
            .iter()
            .any(|(_, msg)| msg == "PERSISTED"),
        "(declared-plugins) did not include the declared core plugin across the eval boundary; messages: {:?}",
        h.peek_pending_messages(),
    );
}

// ── configure-statusline! ─────────────────────────────────────────────────

#[test]
fn configure_statusline_sets_left_section() {
    use hume_editor::statusline::StatusElement;
    let mut mock = MockHost::new();
    let mut h = prelude_host(&mut mock);

    h.eval_source(
        r#"(configure-statusline! '("Mode" "FileName") '() '("Position"))"#,
        &mut mock,
    )
    .unwrap();

    assert_eq!(
        mock.settings.statusline().left,
        vec![StatusElement::Mode, StatusElement::FileName]
    );
    assert_eq!(mock.settings.statusline().center, vec![]);
    assert_eq!(
        mock.settings.statusline().right,
        vec![StatusElement::Position]
    );
}

#[test]
fn configure_statusline_all_sections() {
    use hume_editor::statusline::StatusElement;
    let mut mock = MockHost::new();
    let mut h = prelude_host(&mut mock);

    h.eval_source(
        r#"(configure-statusline!
             '("Position" "FileName" "DirtyIndicator")
             '("SearchMatches")
             '("Separator" "Mode"))"#,
        &mut mock,
    )
    .unwrap();

    assert_eq!(
        mock.settings.statusline().left,
        vec![
            StatusElement::Position,
            StatusElement::FileName,
            StatusElement::DirtyIndicator
        ]
    );
    assert_eq!(
        mock.settings.statusline().center,
        vec![StatusElement::SearchMatches]
    );
    assert_eq!(
        mock.settings.statusline().right,
        vec![StatusElement::Separator, StatusElement::Mode]
    );
}

#[test]
fn configure_statusline_empty_sections() {
    let mut mock = MockHost::new();
    let mut h = prelude_host(&mut mock);

    h.eval_source("(configure-statusline! '() '() '())", &mut mock)
        .unwrap();

    assert!(mock.settings.statusline().left.is_empty());
    assert!(mock.settings.statusline().center.is_empty());
    assert!(mock.settings.statusline().right.is_empty());
}

#[test]
fn configure_statusline_unknown_element_errors() {
    let mut mock = MockHost::new();
    let mut h = prelude_host(&mut mock);

    let err = h
        .eval_source(
            r#"(configure-statusline! '("NotAnElement") '() '())"#,
            &mut mock,
        )
        .unwrap_err();
    assert!(err.contains("NotAnElement"), "got: {err}");
}

#[test]
fn configure_statusline_empty_element_name_errors() {
    let mut mock = MockHost::new();
    let mut h = prelude_host(&mut mock);

    let err = h
        .eval_source(r#"(configure-statusline! '("Mode" "") '() '())"#, &mut mock)
        .unwrap_err();
    assert!(err.contains("empty element name"), "got: {err}");
}

#[test]
fn configure_statusline_new_elements() {
    use hume_editor::statusline::StatusElement;
    let mut mock = MockHost::new();
    let mut h = prelude_host(&mut mock);

    h.eval_source(
        r#"(configure-statusline! '("LineEnding") '() '("Cwd"))"#,
        &mut mock,
    )
    .unwrap();

    assert_eq!(
        mock.settings.statusline().left,
        vec![StatusElement::LineEnding]
    );
    assert_eq!(mock.settings.statusline().center, vec![]);
    assert_eq!(mock.settings.statusline().right, vec![StatusElement::Cwd]);
}

#[test]
fn configure_statusline_reads_back_as_the_sections_written() {
    let mut mock = MockHost::new();
    let mut h = prelude_host(&mut mock);

    h.eval_source(
        r#"(configure-statusline! '("Mode" "FileName") '() '("Position"))
           (unless (equal? (get-option "statusline")
                           (hashmap (make-default-comparator) 'left '("Mode" "FileName") 'center '() 'right '("Position")))
             (error (text-of (get-option "statusline"))))"#,
        &mut mock,
    )
    .unwrap();
}

#[test]
fn set_option_statusline_takes_the_hashmap_get_option_returns() {
    use hume_editor::statusline::StatusElement;
    let mut mock = MockHost::new();
    let mut h = host();

    h.eval_source(
        r#"(set-option! "statusline" (hashmap (make-default-comparator) 'left '("Mode") 'center '("Cwd") 'right '()))"#,
        &mut mock,
    )
    .unwrap();

    assert_eq!(mock.settings.statusline().left, vec![StatusElement::Mode]);
    assert_eq!(mock.settings.statusline().center, vec![StatusElement::Cwd]);
    assert!(mock.settings.statusline().right.is_empty());
}

#[test]
fn a_statusline_given_as_text_raises() {
    let mut mock = MockHost::new();
    let mut h = host();

    let err = h
        .eval_source(r#"(set-option! "statusline" "Mode||Position")"#, &mut mock)
        .unwrap_err();
    assert!(
        err.contains(
            "invalid value for 'statusline': expected a statusline sections hashmap, got a string"
        ),
        "got: {err}"
    );
}

#[test]
fn a_statusline_hashmap_needs_all_three_sections() {
    let mut mock = MockHost::new();
    let mut h = host();

    let err = h
        .eval_source(
            r#"(set-option! "statusline" (hashmap (make-default-comparator) 'left '("Mode") 'right '()))"#,
            &mut mock,
        )
        .unwrap_err();
    assert!(err.contains("'center"), "got: {err}");
}

#[test]
fn only_the_statusline_takes_a_sections_hashmap() {
    let mut mock = MockHost::new();
    let mut h = host();

    let err = h
        .eval_source(
            r#"(set-option! "theme" (hashmap (make-default-comparator) 'left '() 'center '() 'right '()))"#,
            &mut mock,
        )
        .unwrap_err();
    assert!(
        err.contains(
            "invalid value for 'theme': expected a string, got a statusline sections hashmap"
        ),
        "got: {err}"
    );
}

#[test]
fn configure_statusline_wrong_arity_errors() {
    let mut mock = MockHost::new();
    let mut h = prelude_host(&mut mock);

    let err = h
        .eval_source("(configure-statusline! '())", &mut mock)
        .unwrap_err();
    assert!(!err.is_empty(), "expected arity error");
}

// ── command-plugin ────────────────────────────────────────────────────────

/// A built-in command is HUME's own.
#[test]
fn command_plugin_names_hume_for_a_native_command() {
    let mut h = host();
    let mut mock = MockHost::new();
    mock.native_names = ["move-right"].into_iter().collect();

    let owner = h
        .eval_source_for_value(r#"(command-plugin "move-right")"#, &mut mock)
        .map(|owner| h.read_for_test(&owner));
    assert_eq!(owner, Ok(ScriptValue::String("hume".to_owned())));
}

/// A name nothing holds has no owner.
#[test]
fn command_plugin_is_false_for_a_free_name() {
    let mut h = host();
    let mut mock = MockHost::new();
    mock.native_names = ["move-right"].into_iter().collect();

    let owner = h
        .eval_source_for_value(r#"(command-plugin "move-rihgt")"#, &mut mock)
        .map(|owner| h.read_for_test(&owner));
    assert_eq!(owner, Ok(ScriptValue::Bool(false)));
}

// ── define-command! keywords ──────────────────────────────────────────────

/// `#:inline-output #t` sets `inline_output: true`; plain `define-command!`
/// sets it to `false`.
#[test]
fn define_command_inline_output_sets_flag() {
    let mut h = host();
    let mut mock = MockHost::new();

    h.eval_source(
        r#"(define-command! "inline-cmd" "doc" (lambda () (+ 1 0)) #:inline-output #t)
           (define-command! "plain-cmd"  "doc" (lambda () (+ 1 0)))"#,
        &mut mock,
    )
    .expect("eval should succeed");

    let inline = mock
        .registered_cmds
        .iter()
        .find(|d| d.name == "inline-cmd")
        .expect("inline-cmd not found");
    let plain = mock
        .registered_cmds
        .iter()
        .find(|d| d.name == "plain-cmd")
        .expect("plain-cmd not found");
    assert!(
        inline.body.inline_output,
        "#:inline-output #t should set inline_output = true"
    );
    assert!(
        !plain.body.inline_output,
        "plain define-command! should set inline_output = false"
    );
}

/// `#:repeatable #t` sets `repeatable: true`; plain `define-command!` does not.
#[test]
fn define_command_repeatable_sets_flag() {
    let mut h = host();
    let mut mock = MockHost::new();

    h.eval_source(
        r#"(define-command! "rep-cmd"   "doc" (lambda () (+ 1 0)) #:repeatable #t)
           (define-command! "plain-cmd" "doc" (lambda () (+ 1 0)))"#,
        &mut mock,
    )
    .expect("eval should succeed");

    let rep = mock
        .registered_cmds
        .iter()
        .find(|d| d.name == "rep-cmd")
        .expect("rep-cmd not found");
    let plain = mock
        .registered_cmds
        .iter()
        .find(|d| d.name == "plain-cmd")
        .expect("plain-cmd not found");
    assert!(
        rep.body.repeatable,
        "#:repeatable #t should set repeatable = true"
    );
    assert!(
        !plain.body.repeatable,
        "plain define-command! should set repeatable = false"
    );
}

/// `#:repeatable #t` and `#:inline-output #t` together must raise a script error
/// and must not register the command.
#[test]
fn repeatable_and_inline_output_mutually_exclusive() {
    let mut h = host();
    let mut mock = MockHost::new();

    let result = h.eval_source(
        r#"(define-command! "bad-cmd" "doc" (lambda () (+ 1 0)) #:repeatable #t #:inline-output #t)"#
            ,
        &mut mock);
    assert!(
        result.is_err(),
        "#:repeatable + #:inline-output must raise an error; got Ok"
    );
    assert!(
        mock.registered_cmds.is_empty(),
        "failed define-command! must not register the command"
    );
}

use hume_core::{BindMode, ConfigOrigin};
use termina::event::{KeyCode, KeyEvent, Modifiers};

use super::editor::editor_host;
use super::*;
use crate::host::KeymapTarget;
use crate::testing::recording_host::RecordingHost;
use crate::{CanonicalKey, Effect};

/// The text of a `config` call refused from a command body.
const CONFIG_REFUSAL: &str =
    "only valid during init.scm or plugin load, not from a script command body";

fn key(c: char) -> CanonicalKey {
    KeyEvent::new(KeyCode::Char(c), Modifiers::NONE).into()
}

/// The effects of `source` run as init code.
fn init_effects(source: &str) -> Vec<Effect> {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    let ran = host.eval("test", source, 1000, &mut editor);
    ran.outcome
        .unwrap_or_else(|halted| panic!("{source:?} halts: {halted:?}"));
    ran.effects
}

fn assert_bind(
    effect: &Effect,
    expected_mode: BindMode,
    expected_keys: &[CanonicalKey],
    expected_cmd: &str,
    expected_keymap: &KeymapTarget,
) {
    let Effect::BindKey {
        mode,
        keys,
        cmd,
        keymap,
        origin,
    } = effect
    else {
        panic!("a bind effect: {effect:?}");
    };
    assert_eq!(
        (mode, keys.as_slice(), cmd.as_str(), keymap, origin),
        (
            &expected_mode,
            expected_keys,
            expected_cmd,
            expected_keymap,
            &ConfigOrigin::User
        )
    );
}

#[test]
fn bind_key_without_a_keymap_binds_the_global_keymap_and_with_one_the_named_keymap() {
    let effects = init_effects(
        r#"(bind-key! 'normal "x" "delete")
           (bind-key! 'insert "y" "move-left" #:keymap "md")"#,
    );
    let [global, named] = effects.as_slice() else {
        panic!("two effects: {effects:?}");
    };
    assert_bind(
        global,
        BindMode::Normal,
        &[key('x')],
        "delete",
        &KeymapTarget::Global,
    );
    assert_bind(
        named,
        BindMode::Insert,
        &[key('y')],
        "move-left",
        &KeymapTarget::Named("md".to_owned()),
    );
}

#[test]
fn unbind_key_names_the_keymap_the_same_way() {
    let effects = init_effects(
        r#"(unbind-key! 'normal "x")
           (unbind-key! 'extend "y" #:keymap "md")"#,
    );
    let [
        Effect::UnbindKey {
            mode: first_mode,
            keys: first_keys,
            keymap: first_keymap,
            origin: first_origin,
        },
        Effect::UnbindKey {
            mode: second_mode,
            keys: second_keys,
            keymap: second_keymap,
            ..
        },
    ] = effects.as_slice()
    else {
        panic!("two unbinds: {effects:?}");
    };
    assert_eq!(
        (
            first_mode,
            first_keys.as_slice(),
            first_keymap,
            first_origin
        ),
        (
            &BindMode::Normal,
            &[key('x')][..],
            &KeymapTarget::Global,
            &ConfigOrigin::User
        )
    );
    assert_eq!(
        (second_mode, second_keys.as_slice(), second_keymap),
        (
            &BindMode::Extend,
            &[key('y')][..],
            &KeymapTarget::Named("md".to_owned())
        )
    );
}

#[test]
fn a_global_bind_is_refused_in_a_command_session_and_a_named_one_runs_there() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    for call in [
        r#"(bind-key! 'normal "x" "delete")"#,
        r#"(unbind-key! 'normal "x")"#,
    ] {
        assert_eq!(
            refusal_on(&mut host, &mut editor, call),
            CONFIG_REFUSAL,
            "{call}"
        );
    }
    let ran = run_session_on(
        &mut host,
        &mut editor,
        r#"(bind-key! 'normal "x" "delete" #:keymap "md")
           (unbind-key! 'normal "z" #:keymap "md")"#,
    );
    ran.outcome.expect("named binds run in a command session");
    assert_eq!(ran.effects.len(), 2);
}

#[test]
fn a_keyword_the_call_does_not_declare_is_refused_before_any_effect() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    for name in ["bind-key!", "unbind-key!"] {
        let call = format!(
            r#"({name} 'normal "x" {} #:map "md")"#,
            if name == "unbind-key!" {
                ""
            } else {
                "\"delete\""
            }
        );
        let ended = host.eval("test", &call, 1000, &mut editor);
        let Err(Halted::Error(report)) = ended.outcome else {
            panic!("{call} ends in an error");
        };
        assert_eq!(
            report.lines().next(),
            Some(format!("unknown keyword argument #<procedure {name}> #:map").as_str()),
            "{call}"
        );
        assert!(ended.effects.is_empty(), "{call}");
    }
}

#[test]
fn a_bad_mode_a_bad_sequence_and_a_long_insert_binding_are_refused() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    for (call, text) in [
        (
            r#"(bind-key! 'visual "x" "delete" #:keymap "md")"#,
            "mode: expected 'normal, 'extend, 'insert, or 'command visual",
        ),
        (
            r#"(bind-key! 'insert "x y" "delete" #:keymap "md")"#,
            r#"a 'insert binding takes a single key, got "x y""#,
        ),
        (
            r#"(bind-key! 'command "ctrl-x a" "delete" #:keymap "md")"#,
            r#"a 'command binding takes a single key, got "ctrl-x a""#,
        ),
        (
            r#"(bind-key! 'insert "ctrl-x ctrl-s" "delete" #:keymap "md")"#,
            r#"a 'insert binding takes a single key, got "ctrl-x ctrl-s""#,
        ),
        (
            r#"(bind-key! 'normal "<NOTAKEY>" "delete" #:keymap "md")"#,
            "unrecognised key name '<NOTAKEY>'",
        ),
        (
            r#"(unbind-key! 'normal "<NOTAKEY>" #:keymap "md")"#,
            "unrecognised key name '<NOTAKEY>'",
        ),
        (
            r#"(bind-key! 'normal 5 "delete" #:keymap "md")"#,
            "key: expected a string 5",
        ),
        (
            r#"(bind-key! 'normal "x" "delete" #:keymap 5)"#,
            "#:keymap: expected a string 5",
        ),
    ] {
        assert_eq!(refusal_on(&mut host, &mut editor, call), text, "{call}");
    }
}

/// Each refusal names the sequence to write, without the ignored Ctrl.
#[test]
fn ctrl_on_a_key_after_a_ctrl_key_is_refused() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    for (spec, plain) in [
        ("ctrl-p ctrl-x", "ctrl-p x"),
        ("c-p c-X", "ctrl-p X"),
        ("ctrl-p a ctrl-b", "ctrl-p a b"),
        ("space ctrl-w ctrl-v", "space ctrl-w v"),
        ("ctrl-p ctrl-alt-x", "ctrl-p alt-x"),
    ] {
        for call in [
            format!(r#"(bind-key! 'normal {spec:?} "delete" #:keymap "md")"#),
            format!(r#"(unbind-key! 'normal {spec:?} #:keymap "md")"#),
        ] {
            assert_eq!(
                refusal_on(&mut host, &mut editor, &call),
                format!("Ctrl is ignored on a key after a Ctrl key: write {plain:?}, not {spec:?}"),
                "{call}"
            );
        }
    }
}

#[test]
fn ctrl_is_kept_where_no_ctrl_key_comes_before_it() {
    let ctrl = |c| key(c).with(Modifiers::CONTROL);
    let effects = init_effects(
        r#"(bind-key! 'normal "z ctrl-f" "delete")
           (bind-key! 'normal "space ctrl-w v" "delete")"#,
    );
    let [last, middle] = effects.as_slice() else {
        panic!("two effects: {effects:?}");
    };
    for (effect, keys) in [
        (last, &[key('z'), ctrl('f')][..]),
        (middle, &[key(' '), ctrl('w'), key('v')][..]),
    ] {
        assert_bind(
            effect,
            BindMode::Normal,
            keys,
            "delete",
            &KeymapTarget::Global,
        );
    }
}

#[test]
fn attach_keymap_and_detach_keymap_queue_the_effect_for_the_panes_buffer() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    let buffer = editor.pane().buffer();
    let ran = run_session_on(
        &mut host,
        &mut editor,
        r#"(let ((p (open-pane)))
             (attach-keymap! p "md")
             (detach-keymap! p "other"))"#,
    );
    ran.outcome.expect("the run returns");
    let [
        Effect::AttachKeymap {
            buffer: attached,
            name: attach,
        },
        Effect::DetachKeymap {
            buffer: detached,
            name: detach,
        },
    ] = ran.effects.as_slice()
    else {
        panic!("an attach and a detach: {:?}", ran.effects);
    };
    assert_eq!(
        (*attached, attach.as_str(), *detached, detach.as_str()),
        (buffer, "md", buffer, "other")
    );
}

#[test]
fn set_register_prefix_arms_the_register_and_refuses_a_name_register_name_rejects() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    run_session_on(&mut host, &mut editor, r#"(set-register-prefix! "k")"#)
        .outcome
        .expect("a valid register arms");
    assert_eq!(
        text_on(
            &mut host,
            &mut editor,
            r#"(begin (set-register-prefix! "c") (register-prefix))"#
        ),
        Some("c".to_owned())
    );
    for (call, text) in [
        (
            r#"(set-register-prefix! "z")"#,
            "invalid register 'z'; valid: 0-9, q, k, c, b",
        ),
        (
            r#"(set-register-prefix! "kk")"#,
            r#"expected a single-character register name, got "kk""#,
        ),
    ] {
        assert_eq!(refusal_on(&mut host, &mut editor, call), text, "{call}");
    }
}

use super::*;

/// The names of the grammar sweeps `effects` are, in order.
fn swept(effects: &[Effect]) -> Vec<&str> {
    effects
        .iter()
        .map(|effect| match effect {
            Effect::GrammarSweep(name) => name.as_str(),
            other => panic!("{other:?} is not a sweep"),
        })
        .collect()
}

/// The fixnum a run of `source` in the `session` ends in.
fn fixnum_in(host: &mut SchemeHost, session: EvalSession, source: &str) -> i64 {
    let rooted = host
        .eval_as(
            "test",
            source,
            session,
            Provenance::own(Owner::User),
            1000,
            &mut NullHost,
        )
        .outcome
        .unwrap_or_else(|halted| panic!("{source:?} halts: {halted:?}"));
    read_rooted(host, &rooted, |_, value| match value {
        Value::Fixnum(n) => n,
        other => panic!("{source:?} gives {other:?}, not a fixnum"),
    })
}

#[test]
fn a_run_hands_back_the_effects_it_queued_in_order() {
    let (mut host, _) = host();
    let ran = host.eval(
        "test",
        "(queue-effect! \"a\") (queue-effect! \"b\") 7",
        1000,
        &mut NullHost,
    );
    assert!(ran.outcome.is_ok());
    assert_eq!(swept(&ran.effects), ["a", "b"]);
}

#[test]
fn a_run_that_raises_hands_back_none_and_the_next_run_starts_empty() {
    let (mut host, _) = host();
    let ran = host.eval(
        "test",
        "(queue-effect! \"a\") (error \"boom\")",
        1000,
        &mut NullHost,
    );
    assert!(matches!(ran.outcome, Err(Halted::Error(_))));
    assert!(ran.effects.is_empty(), "{:?}", ran.effects);

    let ran = host.eval("test", "(queue-effect! \"c\")", 1000, &mut NullHost);
    assert_eq!(swept(&ran.effects), ["c"]);
}

#[test]
fn a_run_that_raises_after_an_activation_succeeded_hands_back_the_activations_effects() {
    let (mut host, _) = host();
    let ran = host.eval(
        "test",
        "(queue-effect! \"outer\")
         (begin-activation!)
         (queue-effect! \"inner\")
         (finish-activation! #t)
         (queue-effect! \"after\")
         (error \"boom\")",
        1000,
        &mut NullHost,
    );
    assert!(matches!(ran.outcome, Err(Halted::Error(_))));
    assert_eq!(swept(&ran.effects), ["inner"]);
}

#[test]
fn a_manifest_finish_with_no_manifest_open_leaves_the_bodys_effects() {
    let (mut host, _) = host();
    let ran = host.eval(
        "test",
        "(import (only (hume %editor) %finish-manifest-load!))
         (begin-activation!)
         (queue-effect! \"inner\")
         (guard (e (#t #f)) (%finish-manifest-load! \"x\" #f))
         (finish-activation! #t)
         (error \"boom\")",
        1000,
        &mut NullHost,
    );
    assert!(matches!(ran.outcome, Err(Halted::Error(_))));
    assert_eq!(swept(&ran.effects), ["inner"]);
}

#[test]
fn a_run_that_returns_after_an_activation_failed_drops_the_activations_effects() {
    let (mut host, _) = host();
    let ran = host.eval(
        "test",
        "(queue-effect! \"outer\")
         (begin-activation!)
         (queue-effect! \"inner\")
         (finish-activation! #f)",
        1000,
        &mut NullHost,
    );
    assert!(ran.outcome.is_ok());
    assert_eq!(swept(&ran.effects), ["outer"]);
}

#[test]
fn the_mode_a_native_sees_follows_the_session_and_the_body_open() {
    let (mut host, _) = host();
    assert_eq!(fixnum(&mut host, "(mode-code)"), 1);

    let callback = captured(&mut host, 0, "mode-code");
    let rooted = host
        .call(ScriptCall::new(callback, vec![]), 1000, &mut NullHost)
        .outcome
        .expect("the call returns");
    let mode = read_rooted(&host, &rooted, |_, value| value);
    assert!(matches!(mode, Value::Fixnum(4)), "{mode:?}");

    let mode = in_body("(mode-code)");
    assert_eq!(fixnum_in(&mut host, EvalSession::Init, &mode), 2);
    assert_eq!(fixnum_in(&mut host, EvalSession::Runtime, &mode), 3);
    assert_eq!(fixnum_in(&mut host, EvalSession::Runtime, "(mode-code)"), 4);
}

#[test]
fn the_owner_inside_a_call_frame_is_the_frames_and_outside_it_the_runs() {
    let (mut host, _) = host();
    assert_eq!(
        fixnum(
            &mut host,
            "(let* ((before (owner-code))
                    (entered (enter-call-as-plugin!))
                    (inside (owner-code)))
               (+ (* 10 before) inside))"
        ),
        23
    );
    assert_eq!(fixnum(&mut host, "(owner-code)"), 2);
}

#[test]
fn a_paste_handler_scope_refuses_writes_through_the_host_until_the_run_ends() {
    let dir = tempfile::tempdir().unwrap();
    let (mut host, _) = host();
    let mut editor = site(&dir);
    run_on(&mut host, &mut editor, "(import (hume fs))");

    let refusal = text_on(
        &mut host,
        &mut editor,
        "(guard (e (#t (error-object-message e)))
           (enter-paste-handler!)
           (set-cwd! \".\")
           \"accepted\")",
    );
    assert_eq!(
        refusal.as_deref(),
        Some("the editor cannot be changed while an on-paste handler runs")
    );
    assert!(editor.set_cwds.is_empty());

    run_on(&mut host, &mut editor, "(set-cwd! \".\")");
    assert_eq!(editor.set_cwds.len(), 1);
}

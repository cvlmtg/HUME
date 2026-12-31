use std::rc::Rc;

use super::{ReadOnly, ReadOnlySession, SessionHost};
use crate::attribution::{EntryFile, EntryId, Owner, PluginId};
use crate::outside::Outside;
use crate::rooted::Callback;
use crate::run_state::{EffectMark, EvalSession, Standing};
use crate::testing::null_host::{EmptyLspHost, NullHost};
use crate::testing::test_support::{RunHarness, untrusted_folder};
use crate::types::Effect;

fn error_text(result: Result<impl Sized, impl ToString>) -> String {
    match result {
        Ok(_) => String::new(),
        Err(e) => e.to_string(),
    }
}

#[test]
fn a_capability_is_reached_while_the_session_may_change_the_editor() {
    let mut h = RunHarness::new();
    let mut host = EmptyLspHost::default();
    let mut ctx = h.run_on(&mut host);
    assert!(ctx.host.live().and_then(|live| live.lsp()).is_ok());
}

#[test]
fn a_capability_the_host_has_is_reached_inside_a_read_only_frame() {
    let mut h = RunHarness::new();
    let mut host = EmptyLspHost::default();
    let mut ctx = h.run_on(&mut host);
    ctx.host.enter_paste_handler_call(Rc::new(Owner::User));
    assert!(ctx.host.live().and_then(|live| live.lsp()).is_ok());
}

#[test]
fn a_capability_of_writes_only_is_refused_inside_a_read_only_frame() {
    let mut h = RunHarness::new();
    let mut ctx = h.run();
    ctx.host.enter_paste_handler_call(Rc::new(Owner::User));
    assert_eq!(
        error_text(ctx.host.background().and_then(|b| b.timers())),
        "not available while an on-paste handler runs"
    );
    assert_eq!(
        ctx.host.take_refusal().as_deref(),
        Some("the editor cannot be changed while an on-paste handler runs")
    );
}

#[test]
fn a_missing_capability_is_not_supported_outside_a_read_only_frame() {
    let mut h = RunHarness::new();
    let mut ctx = h.run();
    assert_eq!(
        error_text(ctx.host.live().and_then(|live| live.edits())),
        "not supported by this host"
    );
}

#[test]
fn a_missing_capability_is_not_available_inside_a_read_only_frame() {
    let mut h = RunHarness::new();
    let mut ctx = h.run();
    ctx.host.enter_paste_handler_call(Rc::new(Owner::User));
    assert_eq!(
        error_text(ctx.host.live().and_then(|live| live.edits())),
        "not available while an on-paste handler runs"
    );
    assert_eq!(ctx.host.take_refusal(), None);
}

#[test]
fn a_read_only_frame_outlives_a_deeper_frame_and_ends_at_its_own() {
    let mut h = RunHarness::new();
    let mut host = EmptyLspHost::default();
    let mut ctx = h.run_on(&mut host);
    let depth = ctx.host.enter_paste_handler_call(Rc::new(Owner::User));
    let deeper = ctx.host.enter_call(Rc::new(Owner::User));
    ctx.host.leave_frames_above(deeper);
    assert_eq!(ctx.host.read_only_reason(), Some(ReadOnly::PasteHandler));
    ctx.host.leave_frames_above(depth);
    assert_eq!(ctx.host.read_only_reason(), None);
    assert!(ctx.host.write().is_ok());
}

#[test]
fn leaving_frames_keeps_a_session_read_only_from_its_start() {
    let mut host = EmptyLspHost::default();
    let mut session = SessionHost::new(
        &mut host,
        EvalSession::Runtime,
        Rc::new(Owner::User),
        Standing::of(None),
        Outside::default(),
    )
    .read_only(ReadOnlySession::Rendering);
    session.leave_frames_above(0);
    assert_eq!(
        session.read_only_reason(),
        Some(ReadOnly::Session(ReadOnlySession::Rendering))
    );
}

#[test]
fn an_effect_is_refused_inside_a_read_only_frame() {
    let mut h = RunHarness::new();
    let mut ctx = h.run();
    ctx.host.enter_paste_handler_call(Rc::new(Owner::User));
    let refused = error_text(ctx.push_effect(Effect::GrammarSweep("rust".to_string())));
    assert!(
        refused.contains("the editor cannot be changed while an on-paste handler runs"),
        "{refused}"
    );
    assert!(ctx.queued_effects().is_empty());
}

#[test]
fn the_first_refusal_of_a_scope_is_the_one_taken() {
    let mut host = NullHost;
    let mut session = SessionHost::new(
        &mut host,
        EvalSession::Runtime,
        Rc::new(Owner::User),
        Standing::of(None),
        Outside::default(),
    );
    session.enter_paste_handler_call(Rc::new(Owner::User));
    assert!(session.permit_plugin_activation().is_err());
    assert!(session.check_write().is_err());
    assert_eq!(
        session.take_refusal().as_deref(),
        Some("a plugin cannot load while an on-paste handler runs")
    );
}

/// Where a session cannot change the editor, if anywhere.
#[derive(Clone, Copy, Debug)]
enum Scope {
    None,
    Rendering,
    LanguageConfig,
    PasteHandler,
}

impl Scope {
    const ALL: [Self; 4] = [
        Self::None,
        Self::Rendering,
        Self::LanguageConfig,
        Self::PasteHandler,
    ];

    /// How a refusal names the scope.
    fn during(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Rendering => Some("while rendering"),
            Self::LanguageConfig => Some("while a language's configuration loads"),
            Self::PasteHandler => Some("while an on-paste handler runs"),
        }
    }
}

/// Where a run is, by what `EvalMode`'s table says each mode is.
#[derive(Clone, Copy, Debug)]
enum Mode {
    Init,
    PluginLoad,
    PluginActivation,
    Command,
}

impl Mode {
    const ALL: [Self; 4] = [
        Self::Init,
        Self::PluginLoad,
        Self::PluginActivation,
        Self::Command,
    ];

    /// Whether the run has live editor state: neither a config's top level
    /// nor a plugin body loaded from it does.
    fn is_live(self) -> bool {
        matches!(self, Self::PluginActivation | Self::Command)
    }
}

#[derive(Clone, Copy, Debug)]
enum Gate {
    Read,
    Write,
    Live,
    LiveWrite,
    Background,
    Brackets,
}

impl Gate {
    const ALL: [Self; 6] = [
        Self::Read,
        Self::Write,
        Self::Live,
        Self::LiveWrite,
        Self::Background,
        Self::Brackets,
    ];
}

/// What a gate did when asked.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Passed,
    Refused(String),
    /// Withheld without an error.
    Withheld,
}

/// What `gate` does in a session of `scope` in `mode`, and the refusal the
/// session records for it.
fn ask(scope: Scope, mode: Mode, gate: Gate) -> (Outcome, Option<String>) {
    let mut host = NullHost;
    let session = match mode {
        Mode::Init | Mode::PluginLoad => EvalSession::Init,
        Mode::PluginActivation | Mode::Command => EvalSession::Runtime,
    };
    let host = SessionHost::new(
        &mut host,
        session,
        Rc::new(Owner::User),
        Standing::of(None),
        Outside::default(),
    );
    let mut host = match scope {
        Scope::Rendering => host.read_only(ReadOnlySession::Rendering),
        Scope::LanguageConfig => host.read_only(ReadOnlySession::LanguageConfig),
        Scope::None | Scope::PasteHandler => host,
    };
    if matches!(mode, Mode::PluginLoad | Mode::PluginActivation) {
        let entry = EntryId::new(
            PluginId::parse("core:gate").expect("a valid plugin name"),
            EntryFile::main(),
        );
        host.push_body(entry, EffectMark::for_test());
    }
    if matches!(scope, Scope::PasteHandler) {
        host.enter_paste_handler_call(Rc::new(Owner::User));
    }
    let refused = |result: Result<(), String>| match result {
        Ok(()) => Outcome::Passed,
        Err(text) => Outcome::Refused(text),
    };
    let outcome = match gate {
        Gate::Read => {
            host.read();
            Outcome::Passed
        }
        Gate::Write => refused(host.write().map(drop)),
        Gate::Live => refused(host.live().map(drop)),
        Gate::LiveWrite => refused(host.live_write().map(drop)),
        Gate::Background => refused(host.background().map(drop)),
        Gate::Brackets => match host.brackets() {
            Some(_) => Outcome::Passed,
            None => Outcome::Withheld,
        },
    };
    (outcome, host.take_refusal())
}

#[test]
fn each_gate_passes_or_refuses_by_the_scope_and_the_mode() {
    const NOT_LIVE: &str = "not available during init evaluation";
    for scope in Scope::ALL {
        let cannot_change = scope
            .during()
            .map(|during| format!("the editor cannot be changed {during}"));
        for mode in Mode::ALL {
            for gate in Gate::ALL {
                let expected = match (gate, mode.is_live(), scope.during()) {
                    (Gate::Read, ..) => (Outcome::Passed, None),
                    (Gate::Write, _, None) => (Outcome::Passed, None),
                    (Gate::Write, _, Some(_)) => (
                        Outcome::Refused(cannot_change.clone().expect("a scope")),
                        cannot_change.clone(),
                    ),
                    (Gate::Live | Gate::LiveWrite | Gate::Background, false, _) => {
                        (Outcome::Refused(NOT_LIVE.to_owned()), None)
                    }
                    (Gate::Live, true, _) => (Outcome::Passed, None),
                    (Gate::LiveWrite | Gate::Background, true, None) => (Outcome::Passed, None),
                    (Gate::LiveWrite, true, Some(_)) => (
                        Outcome::Refused(cannot_change.clone().expect("a scope")),
                        cannot_change.clone(),
                    ),
                    (Gate::Background, true, Some(during)) => (
                        Outcome::Refused(format!("not available {during}")),
                        cannot_change.clone(),
                    ),
                    (Gate::Brackets, _, None) => (Outcome::Passed, None),
                    (Gate::Brackets, _, Some(_)) => (Outcome::Withheld, None),
                };
                assert_eq!(
                    ask(scope, mode, gate),
                    expected,
                    "{gate:?} in {mode:?} with {scope:?}"
                );
            }
        }
    }
}

// ── a run restricted by an untrusted folder ─────────────────────────────────

fn body() -> EntryId {
    EntryId::main(PluginId::Core("gate".into()))
}

#[test]
fn a_restricted_run_of_a_command_may_not_reach_outside_the_editor() {
    let mut h = RunHarness::new();
    let mut ctx = h.restricted_run(EvalSession::Runtime, untrusted_folder());
    let refusal = ctx.permit_outside("write-file!").unwrap_err();
    assert!(
        refusal.contains("write-file!") && refusal.contains(":trust"),
        "{refusal}"
    );
    let folder = untrusted_folder().folder().display().to_string();
    assert!(refusal.contains(&folder), "{refusal}");
}

#[test]
fn a_run_no_folder_restricts_reaches_outside() {
    let mut h = RunHarness::new();
    let mut ctx = h.run();
    ctx.permit_outside("write-file!")
        .expect("the run reaches outside");
    drop(ctx);
    assert_eq!(h.messages, vec![]);
}

#[test]
fn startup_code_and_a_plugin_body_reach_outside_in_a_restricted_run() {
    let mut h = RunHarness::new();
    let mut ctx = h.restricted_run(EvalSession::Init, untrusted_folder());
    ctx.permit_outside("write-file!")
        .expect("the run reaches outside");
    drop(ctx);

    let mut ctx = h.restricted_run(EvalSession::Runtime, untrusted_folder());
    ctx.host.push_body(body(), EffectMark::for_test());
    ctx.permit_outside("write-file!")
        .expect("the run reaches outside");
    ctx.host.pop_body();
    assert!(ctx.permit_outside("write-file!").is_err());
}

/// The log is HUME's, so a script that catches the error cannot hide it,
/// and it names a refusal once however often a handler repeats it.
#[test]
fn a_refusal_is_logged_once_as_a_warning_naming_who_what_and_where() {
    let mut h = RunHarness::new();
    for _ in 0..2 {
        let mut ctx = h.restricted_run(EvalSession::Runtime, untrusted_folder());
        let _ = ctx.permit_outside("write-file!");
    }
    let [(severity, text)] = h.messages.as_slice() else {
        panic!("expected one message, found {:?}", h.messages);
    };
    assert_eq!(*severity, hume_core::Severity::Warning);
    assert!(
        text.starts_with("user: ") && text.contains("write-file!"),
        "{text}"
    );
}

/// A command's code hands its work over restricted. A plugin's body is
/// setup code, the only code that registers a hook, and hands over none.
#[test]
fn work_handed_over_in_a_restricted_run_stays_restricted_and_a_bodys_does_not() {
    let mut h = RunHarness::new();
    let mut ctx = h.restricted_run(EvalSession::Runtime, untrusted_folder());
    let proc = || crate::rooted::Rooted::for_test(crate::ScriptValue::ABSENT);
    assert_eq!(
        Callback::capture(&ctx, proc()).standing().restricted_by(),
        Some(&untrusted_folder())
    );
    ctx.host.push_body(body(), EffectMark::for_test());
    assert_eq!(
        Callback::capture(&ctx, proc()).standing().restricted_by(),
        None
    );
}

/// The interpreter's own gate refuses and credits as the natives do: it
/// follows each frame the code running enters and leaves.
#[test]
fn the_interpreters_gate_follows_the_code_running() {
    let mut h = RunHarness::new();
    let gate = h.outside();
    let logged = |what: &str| {
        let mut line = None;
        if let Some(refused) = gate.refuse(what) {
            refused.logged(|_, logged| line = Some(logged));
        }
        line
    };
    let mut ctx = h.restricted_run(EvalSession::Runtime, untrusted_folder());
    let line = logged("in the command").expect("a command is refused");
    assert!(line.starts_with("user: in the command: "), "{line}");

    ctx.host.push_body(body(), EffectMark::for_test());
    assert_eq!(logged("in a body"), None);
    ctx.host.pop_body();
    let line = logged("after the body").expect("the command is refused again");
    assert!(line.starts_with("user: after the body: "), "{line}");

    let called = Rc::new(Owner::Plugin(body()));
    let depth = ctx.host.enter_call(Rc::clone(&called));
    let line = logged("in a called command").expect("a called command is refused");
    assert!(
        line.starts_with(&format!("{called}: in a called command: ")),
        "{line}"
    );
    ctx.host.leave_frames_above(depth);
    let line = logged("after the call").expect("the command is refused again");
    assert!(line.starts_with("user: after the call: "), "{line}");
}

/// The wording of a refusal, with `<folder>` for the folder it names.
#[test]
fn a_refusal_names_what_was_refused_and_the_folder_to_trust() {
    use crate::outside::Restricted;
    use hume_platform::path::{AbsolutePath, display_form};

    let folder = AbsolutePath::rooted("/untrusted");
    let shown = |refusal: String| refusal.replace(&*display_form(&folder), "<folder>");
    let by = Restricted::By(untrusted_folder());
    insta::assert_snapshot!(
        shown(by.refusal("write-file!")),
        @"write-file!: refused while a file in <folder> is in view: that folder is not trusted (:trust)"
    );
    let cwd = Restricted::In(folder.clone());
    insta::assert_snapshot!(
        shown(cwd.refusal("run-capture!")),
        @"run-capture!: refused: no program runs in <folder>, which is not in a trusted folder (:trust)"
    );
}

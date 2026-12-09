//! `#:inline-output` reached via `(call! …)` from a key-bound command's own
//! body, a hook, or a queued timer thunk, rather than dispatched directly
//! by keypress or `:`. See `Editor::call_script_command_body`'s doc for the
//! direct-dispatch case this complements; `dispatch.rs`'s own
//! `inline_output_commands_own_warning_does_not_shadow_its_own_reload_confirm`
//! (`disk_change/`) and the `unix::injections_editor` bracket tests cover
//! that side.
//!
//! Every probe here is `(terminal-probe tag)` ([`TERMINAL_PROBE`]): it calls
//! `(claim-terminal!)`, which claims the terminal as a program does, leaving
//! the editor's screen first, inside an `#:inline-output` command's frame,
//! and raises outside one, and logs `tag-open` or `tag-closed` for the
//! branch it took.

use super::*;
use crate::editor::tui::Tui;
use hume_core::BindMode;

/// Bind `cmd` to `\` in Normal mode: the one key every test here uses, so a
/// bound command's body can be reached with a single `feed_event`.
fn bind_backslash(ed: &mut Editor, cmd: &str) {
    ed.state.config.keymap.bind(
        BindMode::Normal,
        &[key('\\')],
        cmd.to_owned().into(),
        false,
        hume_core::ConfigOrigin::User,
    );
}

/// Defines `(claim-terminal!)`, which runs a program that does not exist
/// with `run-inline-output!`: the terminal is claimed before the program is
/// started, so the call leaves the editor's screen inside an
/// `#:inline-output` command's frame and raises outside one. The failure to
/// start the program is not raised. Then defines `(terminal-probe tag)`,
/// which logs `tag-open` when the claim is granted and `tag-closed` when it
/// raises.
const TERMINAL_PROBE: &str = r#"(define (claim-terminal!)
  (guard (e ((string-contains (error-text e) "hume-no-such-program") #t))
    (run-inline-output! "hume-no-such-program" '())))
(define (terminal-probe tag)
  (log! 'warning (guard (_ (#t (string-append tag "-closed")))
                (claim-terminal!) (string-append tag "-open"))))"#;

fn logged(ed: &Editor, needle: &str) -> bool {
    ed.state
        .message_log
        .entries()
        .any(|e| e.text.contains(needle))
}

/// Build an editor over `"-[a]>bcdef\n"` with its screen up, define
/// [`TERMINAL_PROBE`] and `source`'s commands, bind `cmd` to `\` in Normal
/// mode, and dispatch it: the setup+dispatch shape every `call!`-nesting
/// test below needs, differing only in `source`/`cmd` and what each asserts
/// afterward. The screen is up, the shape a key dispatch has.
fn dispatch_backslash(source: &str, cmd: &str) -> Editor {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    ed.tui = Tui::OnHeadless;
    run(&mut ed, tmp.path(), &format!("{TERMINAL_PROBE}\n{source}"));
    bind_backslash(&mut ed, cmd);
    ed.feed_event(key('\\'));
    ed
}

// ── call! reaches a declared command ────────────────────────────────────────

/// A plain (non-`#:inline-output`) editor command's own body can `call!` an
/// `#:inline-output` command and have *that* command claim the terminal:
/// `%apply-command!` (`hume-scripting`'s `editor.scm`) arms the bracket with
/// `(%arm-inline-output! name)` around its `(apply proc args)`, the way
/// keypress/`:` dispatch arms it.
///
/// Also covers the depth-`0` restore: `trigger` itself is not declared
/// `#:inline-output`, so `%arm-inline-output!` returns `#f` for it and its
/// own body has no frame open both before and after the nested `call!`: the
/// common case, distinct from `nested_call_bang_restores_the_outer_commands_state`
/// below, where the *outer* command is itself declared and restores to depth
/// `1`. `%apply-command!` discriminates "no restore" from "restore to this
/// depth" with `(when depth …)`, and a depth of `0` counts as true. The
/// after-open/after-closed pair here exercises that depth-`0` branch.
#[test]
fn call_bang_to_inline_output_editor_command_opens_a_frame() {
    let ed = dispatch_backslash(
        r#"(define-command! "inner-probe" "" (lambda () (terminal-probe "inner")) #:inline-output #t)
           (define-command! "trigger" ""
             (lambda ()
               (call! "inner-probe")
               (terminal-probe "trigger-after")))"#,
        "trigger",
    );

    assert!(
        logged(&ed, "inner-open"),
        "call! to an #:inline-output command must let the terminal be claimed; messages: {:?}",
        ed.state.message_log.entries().collect::<Vec<_>>()
    );
    assert!(
        logged(&ed, "trigger-after-closed"),
        "trigger must have no frame open once inner-probe's call! returns; \
         messages: {:?}",
        ed.state.message_log.entries().collect::<Vec<_>>()
    );
    assert!(!logged(&ed, "trigger-after-open"));
}

/// A typed command is never reachable through `call!`, which only ever
/// resolves mappable procs, so declaring one `#:inline-output` gives it no
/// `call!` path to arm through.
#[test]
fn call_bang_to_inline_output_typed_command_is_unreachable() {
    let ed = dispatch_backslash(
        r#"(define-typed-command! "inner-typed-probe" ""
             (lambda () (log! 'warning "should-not-run"))
             #:inline-output #t)
           (define-command! "trigger" "" (lambda () (call! "inner-typed-probe")))"#,
        "trigger",
    );

    assert!(
        !logged(&ed, "should-not-run"),
        "a typed command's body must never run via call!"
    );
    assert!(
        logged(&ed, "run it as `:inner-typed-probe`"),
        "call! to a typed-only name raises with the typed-command hint"
    );
    assert_eq!(
        ed.inline_output_enter_count(),
        0,
        "nothing armed, so the bracket must never have been entered"
    );
}

// ── A non-declared call! never touches the bracket ─────────────────────────

/// `call!` to a command that is *not* declared `#:inline-output` must never
/// arm the bracket, even mid-body of an unrelated command and even with a
/// live TUI.
///
/// The declared-flag check in `EditorHostImpl::arm_inline_output` is what
/// keeps `plain-inner` from seeing an open frame it never declared.
#[test]
fn call_bang_to_a_non_declared_command_never_arms() {
    let ed = dispatch_backslash(
        r#"(define-command! "plain-inner" "" (lambda () (terminal-probe "plain-inner")))
           (define-command! "trigger" "" (lambda () (call! "plain-inner")))"#,
        "trigger",
    );

    assert!(
        logged(&ed, "plain-inner-closed"),
        "a call! to a non-declared command must never open a frame"
    );
    assert!(!logged(&ed, "plain-inner-open"));
}

// ── Nesting ──────────────────────────────────────────────────────────────────

/// An `#:inline-output` command already dispatched (and already past its
/// first print, so the alt-screen has already been entered) that `call!`s a
/// *second* `#:inline-output` command mid-body must have its own remaining
/// prints still write once the nested call returns. The nested
/// arm must truncate back to its own saved depth, not wipe the whole stack.
#[test]
fn nested_call_bang_restores_the_outer_commands_state() {
    let ed = dispatch_backslash(
        r#"(define-command! "nested-inner" "" (lambda () (log! 'warning "inner-ran")) #:inline-output #t)
           (define-command! "nested-outer" ""
             (lambda ()
               (terminal-probe "outer-before")
               (call! "nested-inner")
               (terminal-probe "outer-after"))
             #:inline-output #t)"#,
        "nested-outer",
    );

    assert!(
        logged(&ed, "outer-before-open"),
        "sanity: outer must open its own bracket first"
    );
    assert!(
        logged(&ed, "inner-ran"),
        "sanity: the nested call must have actually run"
    );
    assert!(
        logged(&ed, "outer-after-open"),
        "outer's bracket must still be open after the nested call! returns; messages: {:?}",
        ed.state.message_log.entries().collect::<Vec<_>>()
    );
    assert!(!logged(&ed, "outer-after-closed"));
}

// ── Error unwind ─────────────────────────────────────────────────────────────

/// A body that raises between `%arm-inline-output!` and
/// `%restore-inline-output!` leaves no frame open once the dispatch ends.
#[test]
fn raise_inside_call_bang_to_inline_output_command_does_not_leak_saved_state() {
    let ed = dispatch_backslash(
        r#"(define-command! "raiser" "" (lambda () (error "boom")) #:inline-output #t)
           (define-command! "outer-raises" "" (lambda () (call! "raiser")) #:inline-output #t)"#,
        "outer-raises",
    );

    assert!(
        !ed.state.inline_output.is_open(),
        "a raise between arm and restore must not leave a stale frame"
    );
}

/// A plain command that catches the raise of a `call!` to an
/// `#:inline-output` command goes on with no frame open: the raising
/// call's bracket ends with it.
#[test]
fn caught_raise_from_call_bang_to_inline_output_command_closes_its_frame() {
    let ed = dispatch_backslash(
        r#"(define-command! "raiser" "" (lambda () (error "boom")) #:inline-output #t)
           (define-command! "plain-catcher" ""
             (lambda ()
               (guard (err (#t #f)) (call! "raiser"))
               (terminal-probe "after-catch")))"#,
        "plain-catcher",
    );

    assert!(
        logged(&ed, "after-catch-closed"),
        "messages: {:?}",
        ed.state.message_log.entries().collect::<Vec<_>>()
    );
}

// ── Hook / timer paths ────────────────────────────────────────────────────────

/// A timer thunk's own `call!` to an `#:inline-output` command must reach
/// a frame too, and leave the bracket closed once the queued-call batch
/// finishes: `run_call_batch`'s own `apply_script_result` call closes it the
/// same way `call_script_command_body` does for direct dispatch (see
/// `apply_script_result`'s own doc).
///
/// The frame's opening does not depend on `apply_script_result`
/// (`scripting/effects.rs`) calling `self.close_inline_output_bracket()`, so
/// the test also asserts the bracket is reset right after the batch that
/// armed it, leaving nothing open for the next dispatch.
#[test]
fn timer_call_bang_to_inline_output_command_opens_a_frame() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"{TERMINAL_PROBE}
           (define-command! "inner-probe" "" (lambda () (terminal-probe "inner")) #:inline-output #t)
           (define-typed-command! "start" "" (lambda () (after! 0 (lambda () (call! "inner-probe")))))"#
        ),
    );

    type_cmd(&mut ed, ":start");
    ed.drain_async_sources();
    ed.settle();

    assert!(
        logged(&ed, "inner-open"),
        "a timer thunk's call! to an #:inline-output command must let the terminal be claimed"
    );
    assert!(!ed.state.inline_output.is_open());
}

// ── Nesting: the alt-screen enters at most once per dispatch ─────────────────
//
// `Tui::OnHeadless` drives the whole state machine (entering the alt-screen,
// `close_inline_output_bracket`'s physical-teardown branch) without a real
// TTY; see `ActiveTui`'s doc, and `disk_change/focus_and_inline_output.rs`'s
// `inline_output_commands_own_warning_does_not_shadow_its_own_reload_confirm`
// for the same pattern.

/// An outer `#:inline-output` command already past its first print (so the
/// alt-screen has already been entered) that `call!`s a second declared
/// command, and then prints again itself after the nested call returns,
/// must still enter the alt-screen exactly once for the whole dispatch.
///
/// The `entered.is_some()` early return in `InlineOutput::needs_enter` keeps
/// `enter_count()` at `1`.
#[test]
fn nested_call_bang_after_entered_does_not_reenter_the_alt_screen() {
    let ed = dispatch_backslash(
        r#"(define-command! "reenter-inner" "" (lambda () (claim-terminal!)) #:inline-output #t)
           (define-command! "reenter-outer" ""
             (lambda ()
               (claim-terminal!)
               (call! "reenter-inner")
               (claim-terminal!))
             #:inline-output #t)"#,
        "reenter-outer",
    );

    assert_eq!(
        ed.inline_output_enter_count(),
        1,
        "the alt-screen must be entered exactly once across the whole nested dispatch"
    );
    assert!(
        !ed.state.inline_output.is_open(),
        "bracket must be closed once dispatch returns"
    );
}

/// The mirror case: an outer command `call!`s a nested declared command
/// *before* its own first print. The nested call enters the alt-screen
/// first, and the outer's own print (after the nested call returns) must
/// not re-enter it either: the outer's own frame is armed but the alt-screen
/// hasn't been entered yet at the moment it arms the nested frame.
///
/// This also depends on the `entered.is_some()` guard.
#[test]
fn nested_call_bang_before_outer_prints_does_not_reenter_the_alt_screen() {
    let ed = dispatch_backslash(
        r#"(define-command! "reenter-inner2" "" (lambda () (claim-terminal!)) #:inline-output #t)
           (define-command! "reenter-outer2" ""
             (lambda ()
               (call! "reenter-inner2")
               (claim-terminal!))
             #:inline-output #t)"#,
        "reenter-outer2",
    );

    assert_eq!(ed.inline_output_enter_count(), 1);
    assert!(!ed.state.inline_output.is_open());
}

// ── Error unwind: a caught (not just an uncaught) raise ──────────────────────

/// A `call!`-armed frame left unpaired by a *caught* script error (the raise
/// never reaches dispatch as an `Err`, unlike
/// `raise_inside_call_bang_to_inline_output_command_does_not_leak_saved_state`
/// above) must still be gone, and the bracket still closed, once the whole
/// dispatch returns. The truncate at the end of every script session
/// (`hume-scripting`'s `RunState::close_session`) is the backstop either
/// way, not just for an uncaught raise: it keeps the next dispatch from
/// inheriting an already-open frame it never armed.
#[test]
fn caught_error_inside_call_bang_still_closes_bracket_and_drains_state() {
    let (mut ed, tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    ed.tui = Tui::OnHeadless;
    // Drain `editor_with_file`'s own `OnBufferEnter` disk check before the
    // external rewrite below, so it can't produce a `confirm` of its own
    // (see `hook_call_bang_…`'s identical drain).
    ed.settle();
    assert!(ed.state.input.confirm().is_none());
    let scm_dir = tempfile::tempdir().unwrap();

    run(
        &mut ed,
        scm_dir.path(),
        r#"(define-command! "raiser2" "" (lambda () (error "boom")) #:inline-output #t)
           (define-command! "outer-catches" ""
             (lambda ()
               (guard (e (#t (log! 'warning "caught"))) (call! "raiser2"))
               (log! 'warning "outer-continued")))"#,
    );
    bind_backslash(&mut ed, "outer-catches");

    // A different length than the fixture's original content, so the
    // on-disk signature differs by size alone regardless of mtime
    // resolution (see `disk_change/mod.rs`'s `rewrite_externally`).
    std::fs::write(&tmp, "hello, world!\n").unwrap();

    ed.feed_event(key('\\'));

    assert!(
        logged(&ed, "outer-continued"),
        "sanity: the outer body must have kept running past the caught raise"
    );
    assert!(
        !ed.state.inline_output.is_open(),
        "the leaked raiser2 frame must not survive the dispatch"
    );
    assert!(
        ed.state.input.confirm().is_some(),
        "raiser2 still ran with the TUI active, so the reload \
         confirm its subprocess caused must still open even though its error \
         was caught"
    );
}

// ── Hook path closes the bracket too ──────────────────────────────────────────

/// A hook body's own `call!` to a declared command must have its bracket
/// closed by `fire_one_event` the same way `run_call_batch` closes it for a
/// timer thunk: both now go through `apply_script_result`'s shared close.
///
/// `is_open()` alone can't tell whether the close actually ran: every script
/// session's own end drains the frame stack unconditionally regardless (see
/// `caught_error_inside_call_bang_…`'s doc).
/// The test checks `close_inline_output_bracket`'s *other*
/// job (queuing `OnFocusGained` because the hook ran with the real
/// terminal), which nothing else in this scenario produces: `OnBufferSave`
/// itself triggers no disk check (`event/pump.rs`'s event-name match
/// groups it with the events `react_to_event` does nothing extra for), and
/// the initial `settle()` drains `editor_with_file`'s own `OnBufferEnter`
/// disk check before the external rewrite below, so that one can't produce
/// a `confirm` of its own either.
#[test]
fn hook_call_bang_to_inline_output_command_closes_the_bracket() {
    let (mut ed, tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    ed.tui = Tui::OnHeadless;
    ed.settle();
    assert!(
        ed.state.input.confirm().is_none(),
        "sanity: nothing has changed on disk yet"
    );

    let scm_dir = tempfile::tempdir().unwrap();
    run(
        &mut ed,
        scm_dir.path(),
        &format!(
            r#"{TERMINAL_PROBE}
           (define-command! "hook-inner-probe" "" (lambda () (claim-terminal!)) #:inline-output #t)
           (register-hook! 'on-buffer-save (lambda (bid) (call! "hook-inner-probe")))"#
        ),
    );

    // A different length than the fixture's original content, so the
    // on-disk signature differs by size alone (see `disk_change/mod.rs`'s
    // `rewrite_externally`).
    std::fs::write(&tmp, "hello, world!\n").unwrap();

    let bid = ed.focused_buffer_id();
    ed.state
        .queue_event(super::super::event::EditorEvent::OnBufferSave { buffer: bid });
    ed.settle();

    assert!(
        ed.state.input.confirm().is_some(),
        "hook-inner-probe ran with the TUI active, so the \
         hook path's close must queue the reload confirm its subprocess \
         caused, the same way direct dispatch's close does"
    );
}

// ── EditorHostImpl::init threads the live terminal state ───────────────────

/// `EditorHostImpl::init`, the constructor behind every init/activation
/// call site, including `Editor::activate_and_register`'s runtime
/// lazy-plugin activation (`scripting/lazy.rs`), must arm `Tui`-aware
/// rather than hardcoding it, since unlike `init.scm`'s own evals, a runtime
/// activation can run with `Editor::run` already owning the terminal.
///
/// Drives the host `EditorHostImpl::init` builds directly (bypassing the
/// declare/activate plugin ceremony, which is orthogonal to this) with `Tui`
/// both `Off` and active, asserting the alt-screen enters only in the latter
/// case.
#[test]
fn editor_host_impl_init_threads_live_tui_into_arm() {
    use hume_scripting::host::EditorHost;

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-command! "init-host-probe" "" (lambda () #t) #:inline-output #t)"#,
    );

    // Off the event loop (`Tui::Off`), the shape `init_scripting`'s own two
    // evals always run in, arms a frame, but
    // `claim_terminal` must never enter the (nonexistent)
    // alt-screen for it.
    {
        let mut host = crate::editor::host_impl::EditorHostImpl::init(
            &mut ed.state,
            &mut ed.view,
            Tui::Off,
            false,
        );
        let output = host
            .output()
            .expect("EditorHostImpl always implements OutputHost");
        let depth = output
            .arm_inline_output("init-host-probe")
            .expect("declared #:inline-output");
        output
            .claim_terminal()
            .expect("no real terminal to fail against");
        output.truncate_inline_output(depth);
    }
    assert_eq!(
        ed.inline_output_enter_count(),
        0,
        "Tui::Off must never enter the alt-screen"
    );

    // Live `Editor::run`: the shape a runtime lazy plugin activation can be
    // in: a `call!`-armed nested command's raw stdout writes must hit the
    // bracket, not a live alt-screen directly.
    {
        let mut host = crate::editor::host_impl::EditorHostImpl::init(
            &mut ed.state,
            &mut ed.view,
            Tui::OnHeadless,
            false,
        );
        let output = host
            .output()
            .expect("EditorHostImpl always implements OutputHost");
        let depth = output
            .arm_inline_output("init-host-probe")
            .expect("declared #:inline-output");
        output
            .claim_terminal()
            .expect("Tui::OnHeadless skips the real I/O");
        output.truncate_inline_output(depth);
    }
    assert_eq!(
        ed.inline_output_enter_count(),
        1,
        "an active Tui must enter the alt-screen exactly once"
    );
}

// ── Open frame ───────────────────────────────────────────────────────────────

/// Whether `ed` has an open `#:inline-output` frame before and after the
/// host built by `host` arms one (`None` when it cannot arm).
fn frame_open_before_and_after_arming(
    ed: &mut Editor,
    host: impl for<'a> Fn(
        &'a mut EditorState,
        &'a mut EngineView,
    ) -> crate::editor::host_impl::EditorHostImpl<'a>,
) -> (bool, Option<bool>) {
    use hume_scripting::host::EditorHost;

    let before = ed.state.inline_output.is_open();
    let depth = host(&mut ed.state, &mut ed.view)
        .output()
        .expect("EditorHostImpl always implements OutputHost")
        .arm_inline_output("frame-probe");
    let after = depth.map(|depth| {
        let open = ed.state.inline_output.is_open();
        host(&mut ed.state, &mut ed.view)
            .output()
            .expect("EditorHostImpl always implements OutputHost")
            .truncate_inline_output(depth);
        open
    });
    (before, after)
}

#[test]
fn an_armed_frame_is_open_whether_or_not_a_screen_is_up() {
    use crate::editor::host_impl::EditorHostImpl;

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-command! "frame-probe" "" (lambda () #t) #:inline-output #t)"#,
    );

    assert_eq!(
        frame_open_before_and_after_arming(&mut ed, |state, view| EditorHostImpl::init(
            state,
            view,
            Tui::Off,
            false
        )),
        (false, Some(true)),
        "no screen up"
    );
    assert_eq!(
        frame_open_before_and_after_arming(&mut ed, |state, view| EditorHostImpl::init(
            state,
            view,
            Tui::OnHeadless,
            false
        )),
        (false, Some(true)),
        "the editor's screen up"
    );
    assert_eq!(
        frame_open_before_and_after_arming(&mut ed, |state, view| EditorHostImpl::new(state, view)),
        (false, None),
        "a host with no say over the terminal"
    );
}

/// `EditorHostImpl::new`, the convenience constructor for callers with no
/// terminal/`OutputHost` need, must have no inline-output authority at all,
/// regardless of whether `Editor::run`'s loop happens to be live. Unlike
/// `init`'s `Tui::Off`, which legitimately means "not in the loop right now"
/// and still runs the bracket's state machine, `new` has nothing to say about
/// the terminal either way: a frame it can't push is a frame it can't
/// mistakenly enter later against whatever `tui` the *next* host it's rebuilt
/// with happens to carry.
#[test]
fn new_host_has_no_inline_output_authority() {
    use hume_scripting::host::{ClaimRefused, EditorHost};

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-command! "new-host-probe" "" (lambda () #t) #:inline-output #t)"#,
    );

    let mut host = crate::editor::host_impl::EditorHostImpl::new(&mut ed.state, &mut ed.view);
    let output = host
        .output()
        .expect("EditorHostImpl always implements OutputHost");
    assert!(
        output.arm_inline_output("new-host-probe").is_none(),
        "a `new` host has no tui to arm a frame against"
    );
    assert_eq!(
        output.claim_terminal(),
        Err(ClaimRefused::NoFrame),
        "nothing to enter without an armed frame"
    );
    assert_eq!(
        ed.inline_output_enter_count(),
        0,
        "a `new` host must never enter the alt-screen"
    );
}

/// A frame armed by a real host must be completed correctly by *any* later
/// host that reaches it (including one with no inline-output authority of
/// its own, `EditorHostImpl::new`), because entry is a property of what the
/// frame itself captured (`Tui::as_active`'s result, and `kitty_enabled`, both
/// at push time), not of whichever host happens to be asking.
/// `claim_terminal` reads both from the frame, never from the
/// completing host's own `tui`/`kitty_enabled`, which on an
/// `EditorHostImpl::new` host are absent and a hardcoded `false`.
#[test]
fn a_later_host_with_no_authority_still_completes_a_frame_armed_by_an_earlier_one() {
    use hume_scripting::host::EditorHost;

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-command! "relay-probe" "" (lambda () #t) #:inline-output #t)"#,
    );

    // A real host, with kitty active, arms the frame: the same shape a
    // top-level dispatch or a `call!`-armed nested command would leave
    // behind.
    {
        let mut host = crate::editor::host_impl::EditorHostImpl::init(
            &mut ed.state,
            &mut ed.view,
            Tui::OnHeadless,
            true,
        );
        host.output()
            .expect("EditorHostImpl always implements OutputHost")
            .arm_inline_output("relay-probe")
            .expect("declared #:inline-output");
    }

    // A different host, with no inline-output authority at all and kitty
    // hardcoded `false`, is the one that ends up completing the entry, e.g.
    // a hook fire built its own `EditorHostImpl` between the arm and the
    // first print. The bracket must still open under the kitty state the
    // arming host captured, not this host's own (stale) `kitty_enabled`.
    {
        let mut host = crate::editor::host_impl::EditorHostImpl::new(&mut ed.state, &mut ed.view);
        host.output()
            .expect("EditorHostImpl always implements OutputHost")
            .claim_terminal()
            .expect("ActiveTui::Headless skips the real I/O");
    }
    assert_eq!(
        ed.inline_output_enter_count(),
        1,
        "the frame's own captured tui must drive entry, regardless of which \
         host asks"
    );
    assert!(
        matches!(
            ed.state.inline_output.take_entered(),
            Some(crate::editor::inline_output::Entered::Headless { kitty: true })
        ),
        "the frame's own captured kitty must drive entry, not the \
         completing host's own (possibly stale) kitty_enabled"
    );
}

// ── A pushed frame must never outlive a dispatch that never reaches a
//    script session ──────────────────────────────────────────────────────────

/// `call_script_command_body` checks whether there is a scripting host to run
/// a declared `#:inline-output` command against before it pushes that
/// command's frame. If `self.scripting` is `None` (the registry still knows the
/// command (it was registered before the host went away), but there is
/// nothing left to call), dispatch returns early without ever starting a
/// script session (whose end truncates to zero, which is what drains every
/// *other* early-exit path) and without calling
/// `close_inline_output_bracket` either. No frame may be pushed on that
/// early return: a later dispatch must not inherit a frame this command
/// never actually opened.
#[test]
fn no_scripting_host_does_not_leak_a_pushed_frame() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-command! "orphan" "" (lambda () (+ 1 0)) #:inline-output #t)"#,
    );
    bind_backslash(&mut ed, "orphan");
    // Simulate the scripting host having gone away after the command was
    // registered: dispatch still resolves `orphan` and its proc from the
    // registry, so it proceeds all the way to `call_script_command_body`
    // before finding out there is no host left to call.
    ed.scripting = None;
    ed.feed_event(key('\\'));

    assert!(
        !ed.state.inline_output.is_open(),
        "a dispatch that never reaches a script session must not leave a pushed frame behind"
    );
}

/// A script command dispatched with no scripting host left to run it
/// reports an error naming the command.
#[test]
fn no_scripting_host_reports_an_error() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-command! "orphan" "" (lambda () (+ 1 0)))"#,
    );
    bind_backslash(&mut ed, "orphan");
    ed.scripting = None;
    ed.feed_event(key('\\'));

    assert!(has_error(&ed, "orphan: scripting is not available"));
}

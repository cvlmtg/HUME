//! Tests for the consolidated `hume_scripting::Effect` log: the
//! platform-neutral atomic-eval contract. The plugin-loading tests (Scheme
//! require strings embed OS paths) live in `unix/scripting_effects.rs`.

use super::*;
use hume_platform::dirs::Dirs;

/// Atomic-eval contract, exercised through `call_script_cmd` (a plain
/// command dispatch, no nested plugin activation involved; that path has
/// its own independent rollback via `pop_effect_marks`, already covered by
/// `hume-scripting`'s `queued_effects_before_failure_are_rolled_back`). A
/// command body that queues a `register-lsp-server!` effect and then errors
/// hands back no effect. With no nested activation to commit anything, the
/// error carries none of the eval's own uncommitted entries.
#[test]
fn failed_command_eval_effects_do_not_leak() {
    let mut ed = editor_from("-[a]>bcdef\n");
    let mut host = bare_host(&Dirs::none());
    {
        let mut ih = init_host!(ed);
        host.eval_source(
            r#"(define-command! "efx-fail" ""
                 (lambda ()
                   (register-lsp-server! "leaked" #:command "leaked-lsp")
                   (error "intentional mid-body failure")))"#,
            &mut ih,
        )
    }
    .expect("define-command! must succeed");

    let result = {
        let mut ih = init_host!(ed);
        host.call_script_cmd_by_name("efx-fail", vec![], &mut ih)
    };
    let err = result.expect_err("the command must fail on its intentional error");
    assert!(
        err.effects.is_empty(),
        "the failed command's queued register-lsp-server! effect must not survive; got: {:?}",
        err.effects
    );
}

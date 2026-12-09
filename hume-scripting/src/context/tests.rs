use crate::run_state::EvalSession;
use crate::testing::test_support::SteelCtxTestHarness;

// ── Mode discriminant ─────────────────────────────────────────────────────

/// `new_init` sets `session = EvalSession::Init`.
#[test]
fn new_init_has_init_session() {
    let mut h = SteelCtxTestHarness::new();
    let ctx = h.ctx_init();
    assert_eq!(
        ctx.session,
        EvalSession::Init,
        "new_init must set session = EvalSession::Init"
    );
}

/// `new_command` sets `session = EvalSession::Runtime`.
#[test]
fn new_command_has_runtime_session() {
    let mut h = SteelCtxTestHarness::new();
    let ctx = h.ctx();
    assert_eq!(
        ctx.session,
        EvalSession::Runtime,
        "new_command must set session = EvalSession::Runtime"
    );
}

/// `new_activation` sets `session = EvalSession::Runtime` (same as command mode).
///
/// Runtime-activated plugin bodies use `new_activation` so `(call! …)` is
/// allowed inside them.  With `EvalSession::Init`, plugin bodies would be
/// blocked from calling native commands.
#[test]
fn new_activation_has_runtime_session() {
    let mut h = SteelCtxTestHarness::new();
    let ctx = h.ctx_activation();
    assert_eq!(
        ctx.session,
        EvalSession::Runtime,
        "new_activation must set session = EvalSession::Runtime"
    );
}

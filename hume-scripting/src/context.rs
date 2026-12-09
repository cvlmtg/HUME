use steel::gc::unsafe_erased_pointers::CustomReference;
use steel::rerrs::SteelErr;

use std::ops::{Deref, DerefMut};

use super::HostBundle;
use super::attribution::{EntryId, Owner, Provenance};
use super::host::EditorHost;
use super::read_only_host::ReadOnlySession;
use super::run_state::{EvalSession, RunState};

/// Context struct borrowed into the Steel engine for the duration of each eval
/// or command call via Steel's `with_mut_reference` API.
///
/// Everything a run reads that is not Steel's is the [`RunState`] it derefs
/// to; persistent scripting state (hooks, attribution, etc.) is held on
/// [`super::HostState`] and borrowed there by reference.
///
/// Editor-domain state is accessed through [`EditorHost`], which is implemented
/// by `EditorHostImpl<'a>` in the editor crate (or `MockHost` in tests).  This
/// removes the direct dependency from the scripting layer onto editor-crate types.
///
/// Builtins registered with `register_fn_with_ctx(HUME_CTX, …)` receive
/// `&mut SteelCtx` as their first argument, injected automatically by Steel.
pub(crate) struct SteelCtx<'a> {
    run: RunState<'a>,
    /// Plugin activations contained mid-session: `finish_lazy_activation`/
    /// `finish_manifest_load` push here instead of letting the body's
    /// error propagate (see their own docs). Drained and reported by
    /// `run_steel_session` once the session ends, in emission order. The
    /// error stays a `SteelErr`: its text needs the Steel engine.
    pub(crate) failed_activations: Vec<(EntryId, SteelErr)>,
}

impl<'a> Deref for SteelCtx<'a> {
    type Target = RunState<'a>;

    fn deref(&self) -> &Self::Target {
        &self.run
    }
}

impl<'a> DerefMut for SteelCtx<'a> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.run
    }
}

impl CustomReference for SteelCtx<'_> {}
steel::custom_reference!(SteelCtx<'a>);

impl<'a> SteelCtx<'a> {
    /// The run state and the failed activations at once, for a shared
    /// function that takes both.
    pub(crate) fn run_and_failures(
        &mut self,
    ) -> (&mut RunState<'a>, &mut Vec<(EntryId, SteelErr)>) {
        (&mut self.run, &mut self.failed_activations)
    }

    /// For a file's evaluation, run as `owner` on its own behalf:
    /// `init.scm` the user's, or one of HUME's own runtime files.
    pub(super) fn new_init(
        host: &'a mut dyn EditorHost,
        host_bundle: HostBundle<'a>,
        owner: Owner,
    ) -> Self {
        Self::build(
            host,
            None,
            host_bundle,
            Provenance::own(owner),
            EvalSession::Init,
        )
    }

    /// A context over `host`, read-only from its start for `read_only`'s
    /// reason when given.
    fn build(
        host: &'a mut dyn EditorHost,
        read_only: Option<ReadOnlySession>,
        host_bundle: HostBundle<'a>,
        base: Provenance,
        session: EvalSession,
    ) -> Self {
        Self {
            run: RunState::new(host, read_only, host_bundle, base, session),
            failed_activations: Vec::new(),
        }
    }

    /// For Rust-side runtime plugin activation (lazy command/event/language activations).
    ///
    /// Identical to `new_init` but with `session = EvalSession::Runtime`: native
    /// `(call! …)` calls inside the plugin body are allowed (they run synchronously
    /// via `run_command_sync`), while `(load-plugin! …)` and `(declare-plugin! …)` are
    /// rejected (registration verbs are init.scm top-level only; a plugin can never
    /// load another plugin). The session's own code is HUME's activation
    /// wrapper; the body it runs is the plugin's.
    pub(super) fn new_activation(
        host: &'a mut dyn EditorHost,
        host_bundle: HostBundle<'a>,
    ) -> Self {
        Self::build(
            host,
            None,
            host_bundle,
            Provenance::own(Owner::Core),
            EvalSession::Runtime,
        )
    }

    /// For a session that runs one proc a script handed over (a command, a
    /// hook handler, a callback), credited as `base`.
    pub(crate) fn new_command(
        host: &'a mut dyn EditorHost,
        host_bundle: HostBundle<'a>,
        base: Provenance,
    ) -> Self {
        Self::build(host, None, host_bundle, base, EvalSession::Runtime)
    }

    /// [`Self::new_command`] for a session that may read the editor but not
    /// change it, for `why`.
    pub(crate) fn new_read_only(
        host: &'a mut dyn EditorHost,
        host_bundle: HostBundle<'a>,
        base: Provenance,
        why: ReadOnlySession,
    ) -> Self {
        Self::build(host, Some(why), host_bundle, base, EvalSession::Runtime)
    }
}

#[cfg(test)]
mod tests;

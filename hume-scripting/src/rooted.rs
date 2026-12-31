//! A script value Rust keeps between runs.
//!
//! The interpreter's collector traces only its own stack, its environments
//! and the values registered as roots. A value held in a Rust struct is
//! invisible to it, so an object reachable only through that value (a
//! captured box, a variable a `set!` changes) is freed by a later
//! collection. A [`Rooted`] holds the root that keeps it.

use crate::ScriptValue;
use crate::attribution::Provenance;
use crate::host::UntrustedFolder;

/// A script value that stays valid across collections for as long as Rust
/// holds it.
#[derive(Clone)]
pub struct Rooted(Repr);

#[derive(Clone)]
enum Repr {
    /// A value of the interpreter, rooted in its heap.
    Root(hume_scheme::Rooted),
    /// A stand-in a test made with no interpreter: the data the host builds
    /// the value from when a call receives it.
    #[cfg(any(test, feature = "test-util"))]
    Data(Box<ScriptValue>),
}

/// What the host makes the value a call receives from.
pub(crate) enum Held<'a> {
    Root(&'a hume_scheme::Rooted),
    #[cfg(any(test, feature = "test-util"))]
    Data(&'a ScriptValue),
}

impl Rooted {
    /// `root`, a value of the interpreter.
    pub(crate) fn from_scheme(root: hume_scheme::Rooted) -> Self {
        Self(Repr::Root(root))
    }

    /// What the host makes the value from.
    pub(crate) fn held(&self) -> Held<'_> {
        match &self.0 {
            Repr::Root(root) => Held::Root(root),
            #[cfg(any(test, feature = "test-util"))]
            Repr::Data(value) => Held::Data(value),
        }
    }

    /// A stand-in for a value a script handed over, which the host builds
    /// from `value` when a call receives it.
    #[cfg(any(test, feature = "test-util"))]
    pub fn for_test(value: ScriptValue) -> Self {
        Self(Repr::Data(Box::new(value)))
    }

    /// The data of a stand-in [`Self::for_test`] made. Panics for a value a
    /// script handed over, which only its host reads
    /// (`SchemeHost::read_for_test`).
    #[cfg(any(test, feature = "test-util"))]
    pub fn read_for_test(&self) -> ScriptValue {
        match &self.0 {
            Repr::Data(value) => (**value).clone(),
            Repr::Root(_) => panic!("a script's value is read through its host"),
        }
    }
}

/// Two stand-ins are equal when their data are. Panics for a value a script
/// handed over: comparing one needs its heap.
#[cfg(any(test, feature = "test-util"))]
impl PartialEq for Rooted {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Repr::Data(a), Repr::Data(b)) => a == b,
            _ => panic!("a script's value is compared through its host"),
        }
    }
}

impl std::fmt::Debug for Rooted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            // The text of an interpreter's value needs its heap.
            Repr::Root(_) => f.write_str("Rooted(<script value>)"),
            #[cfg(any(test, feature = "test-util"))]
            Repr::Data(value) => f.debug_tuple("Rooted").field(value).finish(),
        }
    }
}

/// A procedure a script handed HUME to call later, credited as the
/// code that handed it over was (its `Provenance`): the call runs as that
/// code's author, so `(plugin-config)` reads that plugin's, and on the same
/// behalf, so a registration it makes ranks as one the handing code made.
///
/// Work a restricted run scheduled stays restricted by the same folder when
/// it runs, whatever file is in view by then, until the user trusts that
/// folder. A hook, a completion source and a formatter are registered by
/// setup code only (`RunState::require_config`), which no folder restricts,
/// so each of their calls is judged by what is in view when it runs.
#[derive(Clone, Debug)]
pub struct Callback {
    proc: Rooted,
    provenance: Provenance,
    restricted_by: Option<UntrustedFolder>,
}

impl Callback {
    pub(crate) fn new(proc: Rooted, provenance: Provenance) -> Self {
        Self {
            proc,
            provenance,
            restricted_by: None,
        }
    }

    /// `proc`, handed over by the code `run` is running: credited as that
    /// code is, and restricted as that code is.
    pub(crate) fn capture(run: &crate::run_state::RunState<'_>, proc: Rooted) -> Self {
        Self {
            restricted_by: run.host.refusing_folder().cloned(),
            ..Self::new(proc, run.provenance())
        }
    }

    /// The untrusted folder that restricted the run this was handed over
    /// in, and restricts its call while it is untrusted.
    pub(crate) fn restricted_by(&self) -> Option<&UntrustedFolder> {
        self.restricted_by.as_ref()
    }

    /// `proc`, as the user's own, for a test that builds a callback no
    /// script handed over.
    #[cfg(any(test, feature = "test-util"))]
    pub fn for_test(proc: ScriptValue) -> Self {
        Self::new(
            Rooted::for_test(proc),
            Provenance::own(crate::attribution::Owner::User),
        )
    }

    pub fn proc(&self) -> &Rooted {
        &self.proc
    }

    pub(crate) fn provenance(&self) -> &Provenance {
        &self.provenance
    }

    /// A call of `proc` credited as this callback, for a helper that calls
    /// this callback's proc in turn (`%call-held-handler`).
    pub(crate) fn wrapped_by(&self, proc: Rooted) -> Self {
        Self {
            proc,
            ..self.clone()
        }
    }
}

/// A [`Callback`] and the arguments a later session calls it with. The
/// host makes the arguments' interpreter values when the call runs.
#[derive(Clone, Debug)]
pub struct ScriptCall {
    callback: Callback,
    args: Vec<ScriptValue>,
}

impl ScriptCall {
    pub fn new(callback: Callback, args: Vec<ScriptValue>) -> Self {
        Self { callback, args }
    }

    #[cfg(any(test, feature = "test-util"))]
    pub fn proc(&self) -> &Rooted {
        self.callback.proc()
    }

    #[cfg(any(test, feature = "test-util"))]
    pub fn args(&self) -> &[ScriptValue] {
        &self.args
    }

    pub(crate) fn into_parts(self) -> (Callback, Vec<ScriptValue>) {
        (self.callback, self.args)
    }
}

#[cfg(test)]
mod tests;

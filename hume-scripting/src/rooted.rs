//! A script value Rust keeps between evaluations, of the Steel host or of
//! the `hume-scheme` one.
//!
//! Steel's collector traces only its own stack, globals and the values
//! registered as roots. A value held in a Rust struct is invisible to it, so a
//! heap cell reachable only through that value (a captured `(box …)` or
//! `set!`-mutated variable) is freed by the next full collection: later reads
//! see whatever reused the slot, or panic once the slot is compacted away.
//! The `hume-scheme` collector frees the same way, and its roots are
//! `hume_scheme::Rooted`.

use std::rc::Rc;

use steel::RootedSteelVal;
use steel::rvals::SteelVal;

use crate::ScriptValue;
use crate::attribution::Provenance;

/// A script value that stays valid across collections for as long as Rust
/// holds it. It belongs to one host, and a read that expects the other
/// host's value panics.
///
/// Mint a Steel one before any later Steel evaluation on this thread, and
/// never in a `static` or `thread_local`: the root lives in a thread-local
/// that is gone during thread teardown.
#[derive(Clone)]
pub struct Rooted(Repr);

#[derive(Clone)]
enum Repr {
    /// Holds nothing the collector manages, so it needs no root.
    Atom(SteelVal),
    /// The root lasts until the last clone drops.
    Root(Rc<RootedSteelVal>),
    /// A value of the `hume-scheme` host, rooted in its heap.
    Scheme(hume_scheme::Rooted),
    /// A stand-in a test made with no interpreter: the data the host builds
    /// the value from when a call receives it.
    #[cfg(any(test, feature = "test-util"))]
    Data(Box<ScriptValue>),
}

/// What the `hume-scheme` host makes the value a call receives from.
pub(crate) enum Held<'a> {
    Root(&'a hume_scheme::Rooted),
    #[cfg(any(test, feature = "test-util"))]
    Data(&'a ScriptValue),
}

impl Rooted {
    pub(crate) fn new(value: SteelVal) -> Self {
        if is_atom(&value) {
            Self(Repr::Atom(value))
        } else {
            Self(Repr::Root(Rc::new(value.as_rooted())))
        }
    }

    /// `root`, a value of the `hume-scheme` host.
    pub(crate) fn from_scheme(root: hume_scheme::Rooted) -> Self {
        Self(Repr::Scheme(root))
    }

    /// The Steel value held. Panics for a `hume-scheme` value.
    pub(crate) fn value(&self) -> &SteelVal {
        match &self.0 {
            Repr::Atom(value) => value,
            Repr::Root(rooted) => rooted.value(),
            Repr::Scheme(_) => panic!("a hume-scheme value was given to the Steel host"),
            #[cfg(any(test, feature = "test-util"))]
            Repr::Data(_) => panic!("a test's stand-in value was given to the Steel host"),
        }
    }

    /// The `hume-scheme` root held. Panics for a Steel value and for a
    /// test's stand-in, which has none.
    pub(crate) fn scheme(&self) -> &hume_scheme::Rooted {
        match self.held() {
            Held::Root(root) => root,
            #[cfg(any(test, feature = "test-util"))]
            Held::Data(_) => panic!("a test's stand-in value has no root"),
        }
    }

    /// What the `hume-scheme` host makes the value from. Panics for a Steel
    /// value.
    pub(crate) fn held(&self) -> Held<'_> {
        match &self.0 {
            Repr::Scheme(root) => Held::Root(root),
            #[cfg(any(test, feature = "test-util"))]
            Repr::Data(value) => Held::Data(value),
            Repr::Atom(_) | Repr::Root(_) => {
                panic!("a Steel value was given to the hume-scheme host")
            }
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
            Repr::Atom(_) | Repr::Root(_) => read_steel(self.value()),
            Repr::Scheme(_) => panic!("a script's value is read through its host"),
        }
    }

    #[cfg(test)]
    fn is_rooted(&self) -> bool {
        !matches!(self.0, Repr::Atom(_))
    }
}

/// `value` as [`Rooted::read_for_test`] reads it.
#[cfg(any(test, feature = "test-util"))]
fn read_steel(value: &SteelVal) -> ScriptValue {
    match value {
        SteelVal::BoolV(b) => ScriptValue::Bool(*b),
        SteelVal::IntV(n) => ScriptValue::Int(*n as i64),
        SteelVal::CharV(c) => ScriptValue::Char(*c),
        SteelVal::StringV(s) => ScriptValue::String(s.as_str().to_owned()),
        SteelVal::ListV(items) => ScriptValue::List(items.iter().map(read_steel).collect()),
        _ => ScriptValue::Held(Rooted::new(value.clone())),
    }
}

/// Two stand-ins are equal when their data are. Panics for a value a script
/// handed over: comparing one needs its heap.
#[cfg(any(test, feature = "test-util"))]
impl PartialEq for Rooted {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Repr::Data(a), Repr::Data(b)) => a == b,
            (Repr::Scheme(_), _) | (_, Repr::Scheme(_)) => {
                panic!("a script's value is compared through its host")
            }
            _ => self.value() == other.value(),
        }
    }
}

/// Variants that hold no `SteelVal` and no heap reference. Anything else,
/// including a variant added by a later steel-core, is rooted.
fn is_atom(value: &SteelVal) -> bool {
    matches!(
        value,
        SteelVal::BoolV(_)
            | SteelVal::NumV(_)
            | SteelVal::IntV(_)
            | SteelVal::Rational(_)
            | SteelVal::BigNum(_)
            | SteelVal::BigRational(_)
            | SteelVal::CharV(_)
            | SteelVal::Void
            | SteelVal::StringV(_)
            | SteelVal::SymbolV(_)
            | SteelVal::ByteVector(_)
            | SteelVal::FuncV(_)
            | SteelVal::MutFunc(_)
            | SteelVal::BuiltIn(_)
    )
}

impl std::fmt::Debug for Rooted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            Repr::Atom(_) | Repr::Root(_) => f.debug_tuple("Rooted").field(self.value()).finish(),
            // The text of a `hume-scheme` value needs its heap.
            Repr::Scheme(_) => f.write_str("Rooted(<hume-scheme value>)"),
            #[cfg(any(test, feature = "test-util"))]
            Repr::Data(value) => f.debug_tuple("Rooted").field(value).finish(),
        }
    }
}

/// A procedure a script handed HUME to call later, credited as the
/// code that handed it over was (its `Provenance`): the call runs as that
/// code's author, so `(plugin-config)` reads that plugin's, and on the same
/// behalf, so a registration it makes ranks as one the handing code made.
#[derive(Clone, Debug)]
pub struct Callback {
    proc: Rooted,
    provenance: Provenance,
}

impl Callback {
    pub(crate) fn new(proc: Rooted, provenance: Provenance) -> Self {
        Self { proc, provenance }
    }

    /// `proc`, handed over by the code `run` is running: the one answer to
    /// whom a procedure a script hands over is credited.
    pub(crate) fn capture(run: &crate::run_state::RunState<'_>, proc: Rooted) -> Self {
        Self::new(proc, run.provenance())
    }

    /// `proc`, as the user's own, for a test that builds a callback no
    /// script handed over.
    #[cfg(any(test, feature = "test-util"))]
    pub fn for_test(proc: ScriptValue) -> Self {
        Self::of_user(Rooted::for_test(proc))
    }

    /// `proc` as the user's own: [`Self::for_test`] for a crate test whose
    /// callback is a real procedure.
    #[cfg(any(test, feature = "test-util"))]
    pub(crate) fn of_user(proc: Rooted) -> Self {
        Self::new(proc, Provenance::own(crate::attribution::Owner::User))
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
        Self::new(proc, self.provenance.clone())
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

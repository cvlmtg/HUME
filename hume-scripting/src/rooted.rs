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
        }
    }

    /// The `hume-scheme` root held. Panics for a Steel value.
    pub(crate) fn scheme(&self) -> &hume_scheme::Rooted {
        match &self.0 {
            Repr::Scheme(root) => root,
            Repr::Atom(_) | Repr::Root(_) => {
                panic!("a Steel value was given to the hume-scheme host")
            }
        }
    }

    /// `value` as the interpreter value a call would receive, rooted, for a
    /// test that stands in for a value a script handed over.
    #[cfg(any(test, feature = "test-util"))]
    pub fn for_test(value: ScriptValue) -> Self {
        crate::value::ArgConverter::default()
            .convert_rooted(vec![value])
            .pop()
            .expect("one value per argument")
    }

    /// The held value read back as data: a boolean, integer, character or
    /// string as itself, a proper list as a `List` of its items read the
    /// same way, and any other value as `Held` of itself.
    #[cfg(any(test, feature = "test-util"))]
    pub fn read_for_test(&self) -> ScriptValue {
        read_steel(self.value())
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

/// Equal when the held values are `equal?`. Panics for a `hume-scheme`
/// value: comparing one needs its heap.
#[cfg(any(test, feature = "test-util"))]
impl PartialEq for Rooted {
    fn eq(&self, other: &Self) -> bool {
        self.value() == other.value()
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

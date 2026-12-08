//! The behaviour of the script procedures both script hosts offer, in
//! functions of Rust data: a Steel builtin and a native of the `hume-scheme`
//! host each decode their arguments, call the one function here, and build
//! their own values from its result.
//!
//! A function here holds a procedure's whole behaviour: its rules, its error
//! texts and its waits. It names neither host's value type, apart from
//! [`text::ScriptRegex`], which is the one value both hosts hold.

pub(crate) mod platform;
pub(crate) mod text;

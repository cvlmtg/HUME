//! `(read-register name)` / `(write-register! name values)` /
//! `(register-name? name)` builtins.
//!
//! A register holds one string per selection captured at yank time, the
//! same `Vec<String>` shape [`crate::host::RegisterHost`] exposes. Reading
//! and writing speak that one shape on both ends: `write-register!` takes a
//! list, `read-register` returns one (or `#f`), so a read result feeds
//! straight back into a write.
//!
//! Macro registers (recorded key sequences) are out of scope: there is no
//! wire format yet for handing a `Vec<KeyEvent>` to Scheme. `read-register`
//! on one answers `#f`, indistinguishable from an empty register. A future
//! addition could serialize the sequence instead, but nothing calls for that
//! today.

use steel::rvals::SteelVal;

use super::SteelResult;
use super::args::{ABSENT, list_to_strings, string_list};
use super::errors::generic_err;
use crate::SteelCtx;
use crate::procedures::registers;

/// `(register-name? name)` → `#t` when `name` is a register that
/// `read-register` and `write-register!` accept.
pub(crate) fn register_name(name: String) -> SteelResult {
    Ok(SteelVal::BoolV(registers::register_name(&name)))
}

/// `(read-register name)` → contents of `name` as a list of strings, or `#f`
/// if it's empty, is the black hole, or holds a recorded macro.
pub(crate) fn read_register(ctx: &mut SteelCtx, name: String) -> SteelResult {
    Ok(registers::read_register(ctx, &name)
        .map_err(generic_err)?
        .map_or(ABSENT, string_list))
}

/// `(write-register! name values)` → store `values` (a list of strings, one
/// per selection) in register `name`.
pub(crate) fn write_register(ctx: &mut SteelCtx, name: String, values: SteelVal) -> SteelResult {
    let values = list_to_strings(values, "values")?;
    registers::write_register(ctx, &name, values).map_err(generic_err)?;
    Ok(SteelVal::Void)
}

#[cfg(test)]
mod tests;

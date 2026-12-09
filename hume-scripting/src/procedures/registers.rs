//! The register procedures both script hosts share.

use hume_ops::register::is_valid_register_name;

use crate::run_state::RunState;

/// The one character `s` holds, `None` for any other length.
fn single_char(s: &str) -> Option<char> {
    let mut chars = s.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => Some(c),
        _ => None,
    }
}

/// `name` as a register: a single character the `"<reg>` keymap prefix
/// accepts (`0`-`9`, `k`, `c`, `b`). One wording for every procedure that
/// takes a register name.
fn register_arg(name: &str) -> Result<char, String> {
    let Some(reg) = single_char(name) else {
        return Err(format!(
            "expected a single-character register name, got {name:?}"
        ));
    };
    if !is_valid_register_name(reg) {
        return Err(format!("invalid register '{reg}'; valid: 0-9, k, c, b"));
    }
    Ok(reg)
}

/// Whether `name` is a register that [`read_register`] and
/// [`write_register`] accept.
pub(crate) fn register_name(name: &str) -> bool {
    single_char(name).is_some_and(is_valid_register_name)
}

/// The contents of `name` as one string per selection, `None` when it is
/// empty, is the black hole, or holds a recorded macro.
pub(crate) fn read_register(
    run: &mut RunState<'_>,
    name: &str,
) -> Result<Option<Vec<String>>, String> {
    let reg = register_arg(name)?;
    Ok(run.host.require_text(|h| h.registers())?.read_register(reg))
}

/// Stores `values`, one string per selection, in register `name`.
pub(crate) fn write_register(
    run: &mut RunState<'_>,
    name: &str,
    values: Vec<String>,
) -> Result<(), String> {
    let reg = register_arg(name)?;
    run.host
        .require_text(|h| h.registers())?
        .write_register(reg, values);
    Ok(())
}

/// Arms the register prefix the remaining `call!`s of this command body
/// capture, until it is set again. Only a session that may change the editor
/// sets it.
pub(crate) fn set_register_prefix(run: &mut RunState<'_>, name: &str) -> Result<(), String> {
    let reg = register_arg(name)?;
    run.check_write()?;
    run.current_register_prefix = Some(reg);
    Ok(())
}

#[cfg(test)]
mod tests;

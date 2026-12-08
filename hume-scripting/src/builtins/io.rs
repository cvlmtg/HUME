//! `print!`, HUME's way to write a line to the terminal.
//!
//! Steel's own print functions write wherever their port points, the
//! editor's screen included. A plugin reports
//! through `log!`, and writes to the terminal with `print!` or a program
//! run by `run-inline-output!`, both only inside an `#:inline-output`
//! command.

use std::io::Write;

use steel::rvals::SteelVal;

use crate::SteelCtx;
use crate::procedures::RunContext;

use super::SteelResult;
use super::errors::generic_err;

/// `(print! text)`: writes `text` and a line break to the terminal, inside
/// an `#:inline-output` command.
///
/// # Errors
/// Called outside an `#:inline-output` command or while the editor cannot
/// change, or the write failed.
pub(crate) fn print(ctx: &mut SteelCtx, text: String) -> SteelResult {
    ctx.claim_terminal().map_err(generic_err)?;
    let mut stdout = std::io::stdout().lock();
    writeln!(stdout, "{text}")
        .and_then(|()| stdout.flush())
        .map_err(generic_err)?;
    Ok(SteelVal::Void)
}

#[cfg(test)]
mod tests;

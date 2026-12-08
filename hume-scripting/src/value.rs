//! The values the editor hands a script, built from Rust data with no
//! interpreter in reach, and the one place they become interpreter values.

use std::process::ExitStatus;
use std::sync::Arc;

use hume_core::{Count, HostToken, OptionValue, PaneHandle};
use hume_editing::hunk::ChangeHunk;
use hume_rope::line::ContentLine;
use hume_rope::offset::ExclusiveRange;
use steel::rvals::SteelVal;

use crate::Rooted;
use crate::builtins::args::{cons_pair, line_range_value, list_of, symbol_hash};
use crate::builtins::commands::count_value;
use crate::builtins::diff::hunk_list_value;
use crate::builtins::ids::{ServerRef, SteelPane};
use crate::host::{option_value_to_steel, process_result, token_value};
use crate::json::{JsonHandle, WireOrigin, to_steel_handle};
use crate::types::{LspErrKind, lsp_err_value};

/// A value the editor passes a script: Rust data the editor built, or a
/// value a script handed over earlier (`Held`). The host makes the
/// interpreter value when the call that receives it runs.
#[derive(Clone, Debug)]
#[cfg_attr(any(test, feature = "test-util"), derive(PartialEq))]
pub enum ScriptValue {
    Bool(bool),
    Int(i64),
    Char(char),
    String(String),
    /// A proper list.
    List(Vec<ScriptValue>),
    /// A hashmap with symbol keys.
    Hash(Vec<(&'static str, ScriptValue)>),
    /// A dotted pair. A list `cdr` makes a list, as `cons` does.
    Pair(Box<ScriptValue>, Box<ScriptValue>),
    Pane(PaneHandle),
    Server(ServerRef),
    /// A JSON value: a scalar crosses as itself (`null` as void), a
    /// container as a handle whose positions decode by `origin`.
    Json {
        value: Arc<serde_json::Value>,
        origin: WireOrigin,
    },
    /// A token for an object the editor keeps, as the integer a script holds.
    Token(HostToken),
    /// An LSP request's `err`: `(hash 'kind k 'message m)`, with `'code`
    /// for a server's own error.
    LspErr {
        kind: LspErrKind,
        message: String,
        code: Option<i64>,
    },
    /// A finished process: `(hash 'stdout s 'stderr s 'exit code)`, `'exit`
    /// `#f` when `status` has no code.
    Process {
        stdout: String,
        stderr: String,
        status: Option<ExitStatus>,
    },
    /// A symbol.
    Symbol(&'static str),
    /// A handle onto a JSON value, even when the value is a scalar.
    JsonHandle(JsonHandle),
    /// A content-line range: `(hash 'start-line s 'end-line e)`.
    LineRange(ExclusiveRange<ContentLine>),
    /// A buffer's changed hunks, `#f` for `None`.
    Hunks(Option<Vec<ChangeHunk>>),
    /// An option's value as `get-option` returns it.
    Setting(OptionValue),
    /// A command's count: `0` when none was typed, as `call!` takes it.
    Count(Count),
    /// A value a script handed over, passed back as itself.
    Held(Rooted),
}

impl ScriptValue {
    /// The interpreter value for `self`. Every `Rooted` it reads a value
    /// from, nested ones included, goes to `roots`: the caller keeps them
    /// until the call that receives the value returns, so a collection
    /// during that call cannot free what the value reaches.
    pub(crate) fn into_steel(self, roots: &mut Vec<Rooted>) -> SteelVal {
        match self {
            Self::Bool(b) => SteelVal::BoolV(b),
            Self::Int(n) => SteelVal::IntV(n as isize),
            Self::Char(c) => SteelVal::CharV(c),
            Self::String(s) => SteelVal::StringV(s.into()),
            Self::List(items) => list_of(items.into_iter().map(|item| item.into_steel(roots))),
            Self::Hash(entries) => symbol_hash(
                entries
                    .into_iter()
                    .map(|(key, value)| (key, value.into_steel(roots))),
            ),
            Self::Pair(car, cdr) => {
                let car = car.into_steel(roots);
                cons_pair(car, cdr.into_steel(roots)).expect("cons accepts any two values")
            }
            Self::Pane(pane) => SteelPane(pane).into_steel_val(),
            Self::Server(server) => server.into_steel_val(),
            Self::Json { value, origin } => to_steel_handle(value, origin),
            Self::Token(token) => token_value(token),
            Self::LspErr {
                kind,
                message,
                code,
            } => lsp_err_value(kind, message, code),
            Self::Process {
                stdout,
                stderr,
                status,
            } => process_result(stdout, stderr, status),
            Self::Symbol(name) => SteelVal::SymbolV(name.into()),
            Self::JsonHandle(handle) => handle.into_steel_val(),
            Self::LineRange(range) => line_range_value(range),
            Self::Hunks(hunks) => hunk_list_value(hunks),
            Self::Setting(value) => option_value_to_steel(value),
            Self::Count(count) => count_value(count),
            Self::Held(held) => {
                let value = held.value().clone();
                roots.push(held);
                value
            }
        }
    }
}

/// Turns the arguments of a call into interpreter values. A test build
/// counts the arguments it built, `Held` ones excluded.
#[derive(Default)]
pub(crate) struct ArgConverter {
    #[cfg(test)]
    built: usize,
}

impl ArgConverter {
    /// `args` as interpreter values, with every `Rooted` they read pushed
    /// onto `roots` (see [`ScriptValue::into_steel`]).
    pub(crate) fn convert(
        &mut self,
        args: impl IntoIterator<Item = ScriptValue>,
        roots: &mut Vec<Rooted>,
    ) -> Vec<SteelVal> {
        args.into_iter()
            .map(|arg| {
                #[cfg(test)]
                if !matches!(arg, ScriptValue::Held(_)) {
                    self.built += 1;
                }
                arg.into_steel(roots)
            })
            .collect()
    }

    /// How many arguments this converter has built.
    #[cfg(test)]
    pub(crate) fn built(&self) -> usize {
        self.built
    }
}

#[cfg(test)]
mod tests;

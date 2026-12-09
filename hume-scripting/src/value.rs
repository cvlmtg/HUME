//! The values the editor hands a script, built from Rust data with no
//! interpreter in reach, and the one place they become Steel values. The
//! `hume-scheme` host makes its own from the same data
//! (`scheme_host/convert.rs`).

use std::process::ExitStatus;
use std::sync::Arc;

use hume_core::{Count, HostToken, OptionValue, PaneHandle};
use hume_editing::hunk::ChangeHunk;
use hume_rope::line::ContentLine;
use hume_rope::offset::{CharOffset, ExclusiveRange};
use steel::rvals::SteelVal;

use crate::Rooted;
use crate::builtins::args::{
    char_range_value, cons_pair, line_range_value, list_of, string_hash, symbol_hash,
};
use crate::builtins::commands::count_value;
use crate::builtins::diff::hunk_list;
use crate::builtins::ids::{ScriptPane, ServerRef};
use crate::host::{option_value_to_steel, process_result, token_value};
use crate::json::{JsonHandle, WireOrigin, to_steel_handle};
use crate::types::{DocSpan, LspErrKind, lsp_err_value};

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
    /// A hashmap with string keys: the shape of a JSON object a script
    /// extends before it is a request's params.
    StringKeyed(Vec<(&'static str, ScriptValue)>),
    /// A dotted pair. A list `cdr` makes a list, as `cons` does.
    Pair(Box<ScriptValue>, Box<ScriptValue>),
    Pane(PaneHandle),
    Server(ServerRef),
    /// A document's URI, or a position or range in it, left unencoded until
    /// a request carrying it is sent.
    Doc(DocSpan),
    /// A JSON value: a scalar crosses as itself (`null` as void on Steel and
    /// the symbol `null` on `hume-scheme`), a container as a handle whose
    /// positions decode by `origin`.
    Json {
        value: Arc<serde_json::Value>,
        origin: WireOrigin,
    },
    /// A JSON `null`, as void on Steel and the symbol `null` on `hume-scheme`.
    Null,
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
    /// A char range: `(hash 'start-char s 'end-char e)`.
    CharRange(ExclusiveRange<CharOffset>),
    /// A content-line range: `(hash 'start-line s 'end-line e)`.
    LineRange(ExclusiveRange<ContentLine>),
    /// A buffer's changed hunks, as `diff-lines` returns them.
    Hunks(Vec<ChangeHunk>),
    /// An option's value as `get-option` returns it.
    Setting(OptionValue),
    /// A command's count: `0` when none was typed, as `call!` takes it.
    Count(Count),
    /// A value a script handed over, passed back as itself.
    Held(Rooted),
}

impl ScriptValue {
    /// What a script sees where there is no value: `#f`, not a sentinel
    /// string or a fabricated count, so a script guards with a plain
    /// `(if arg ...)`.
    pub const ABSENT: ScriptValue = ScriptValue::Bool(false);

    /// The Steel value a builtin returns for `self`. A `Held` value's root
    /// drops here: the returned value is on Steel's stack before a collection
    /// can run, so it needs no root.
    pub(crate) fn into_steel_return(self) -> SteelVal {
        self.into_steel(&mut Vec::new())
    }

    /// The interpreter value for `self`. Every `Rooted` it reads a value
    /// from, nested ones included, goes to `roots`.
    fn into_steel(self, roots: &mut Vec<Rooted>) -> SteelVal {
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
            Self::StringKeyed(entries) => string_hash(
                entries
                    .into_iter()
                    .map(|(key, value)| (key, value.into_steel(roots))),
            ),
            Self::Pane(pane) => ScriptPane(pane).into_steel_val(),
            Self::Server(server) => server.into_steel_val(),
            Self::Doc(DocSpan::Uri(uri)) => uri.into_steel_val(),
            Self::Doc(DocSpan::Pos(pos)) => pos.into_steel_val(),
            Self::Doc(DocSpan::Range(range)) => range.into_steel_val(),
            Self::Json { value, origin } => to_steel_handle(value, origin),
            Self::Null => SteelVal::Void,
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
            Self::CharRange(range) => char_range_value(range),
            Self::LineRange(range) => line_range_value(range),
            Self::Hunks(hunks) => hunk_list(hunks),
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
    /// `args` as interpreter values, with the roots of every `Rooted` they
    /// read.
    pub(crate) fn convert(&mut self, args: impl IntoIterator<Item = ScriptValue>) -> ConvertedArgs {
        let mut roots = Vec::new();
        let values = args
            .into_iter()
            .map(|arg| {
                #[cfg(test)]
                if !matches!(arg, ScriptValue::Held(_)) {
                    self.built += 1;
                }
                arg.into_steel(&mut roots)
            })
            .collect();
        ConvertedArgs { values, roots }
    }

    /// `args` converted once and each rooted, for calls that share them.
    pub(crate) fn convert_rooted(&mut self, args: Vec<ScriptValue>) -> Vec<Rooted> {
        self.convert(args)
            .call(|values| values.into_iter().map(Rooted::new).collect())
    }

    /// How many arguments this converter has built.
    #[cfg(test)]
    pub(crate) fn built(&self) -> usize {
        self.built
    }
}

/// The interpreter values of a call's arguments and the roots of the
/// `Rooted`s they read. A value reaches what it read from a `Rooted` without
/// rooting it, so the values come out only through [`Self::call`], which
/// keeps the roots until the call returns: a collection during the call
/// cannot free what an argument reaches.
#[must_use]
pub(crate) struct ConvertedArgs {
    // steel-val-transient: passed to the call `call` runs, `roots` kept until it returns.
    values: Vec<SteelVal>,
    roots: Vec<Rooted>,
}

impl ConvertedArgs {
    /// Runs `call` on the values, with the roots kept until it returns.
    pub(crate) fn call<R>(self, call: impl FnOnce(Vec<SteelVal>) -> R) -> R {
        let Self { values, roots } = self;
        let result = call(values);
        drop(roots);
        result
    }
}

#[cfg(test)]
mod tests;

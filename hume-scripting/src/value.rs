//! The values the editor hands a script, built from Rust data with no
//! interpreter in reach. The host makes the interpreter values from them
//! (`scheme_host/convert.rs`).

use std::process::ExitStatus;
use std::sync::Arc;

use hume_core::{Count, HostToken, OptionValue, PaneHandle};
use hume_editing::hunk::ChangeHunk;
use hume_rope::line::ContentLine;
use hume_rope::offset::{CharOffset, ExclusiveRange};

use crate::Rooted;
use crate::ids::ServerRef;
use crate::json::{JsonHandle, WireOrigin};
use crate::types::{DocSpan, LspErrKind};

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
    /// A JSON value: a scalar crosses as itself (`null` as the symbol
    /// `null`), a container as a handle whose positions decode by `origin`.
    Json {
        value: Arc<serde_json::Value>,
        origin: WireOrigin,
    },
    /// A JSON `null`, the symbol `null` to a script.
    Null,
    /// A token for an object the editor keeps, as the integer a script holds.
    Token(HostToken),
    /// An LSP request's `err`: a hashmap `'kind k 'message m`, with `'code`
    /// for a server's own error.
    LspErr {
        kind: LspErrKind,
        message: String,
        code: Option<i64>,
    },
    /// A finished process: a hashmap `'stdout s 'stderr s 'exit code`, `'exit`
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
    /// A char range: a hashmap `'start-char s 'end-char e`.
    CharRange(ExclusiveRange<CharOffset>),
    /// A content-line range: a hashmap `'start-line s 'end-line e`.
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
}

//! The libraries of natives HUME defines on a [`SchemeHost`](super::SchemeHost).

use std::path::Path;

use hume_scheme::{Error, Heap, Interpreter, LibraryNamePart, NamedParameter, Native, Value};

use super::{ScriptEmbedding, convert};
use crate::ScriptValue;
use crate::procedures::fs::FsError;

/// A native function that refuses, with the text of
/// [`RunState::require_cmd`](crate::run_state::RunState::require_cmd), where
/// the session's mode does not admit a `cmd` call, and otherwise runs
/// `function`. The gate runs before `function` decodes an argument.
macro_rules! cmd {
    ($function:path) => {{
        fn gated(
            ctx: &mut $crate::scheme_host::ScriptCtx<'_>,
            heap: &mut ::hume_scheme::Heap,
            arguments: &[::hume_scheme::Value],
        ) -> ::std::result::Result<::hume_scheme::Value, ::hume_scheme::Error> {
            ctx.require_cmd()
                .map_err($crate::scheme_host::libraries::raise)?;
            $function(ctx, heap, arguments)
        }
        gated
    }};
}

/// [`cmd!`] for a `config` call: it refuses, with the text of
/// [`RunState::require_config`](crate::run_state::RunState::require_config),
/// where the session is a command body.
macro_rules! config {
    ($function:path) => {{
        fn gated(
            ctx: &mut $crate::scheme_host::ScriptCtx<'_>,
            heap: &mut ::hume_scheme::Heap,
            arguments: &[::hume_scheme::Value],
        ) -> ::std::result::Result<::hume_scheme::Value, ::hume_scheme::Error> {
            ctx.require_config()
                .map_err($crate::scheme_host::libraries::raise)?;
            $function(ctx, heap, arguments)
        }
        gated
    }};
}

pub(super) mod editor;
pub(super) mod fs;
pub(super) mod platform;
pub(super) mod process;
pub(super) mod text;

/// The source library a [`HumeLibrary`] has, whose procedures written in
/// Scheme sit beside its natives.
pub(super) struct SourceLibrary {
    /// The members of the library's name, each an identifier.
    pub(super) name: &'static [&'static str],
    /// The names its Scheme defines and exports.
    pub(super) scheme_exports: &'static [&'static str],
    /// Its declarations: the imports and the `begin` that follow the
    /// `define-library` header.
    pub(super) text: &'static str,
}

/// One library HUME provides: a library of natives and, for some, a source
/// library over it.
pub(super) struct HumeLibrary {
    /// The members of the name of the library of natives.
    pub(super) natives: &'static [&'static str],
    /// The natives scripts can import.
    pub(super) exported: &'static [&'static [Native<ScriptEmbedding>]],
    /// The natives only the source library imports.
    pub(super) private: &'static [&'static [Native<ScriptEmbedding>]],
    pub(super) source: Option<SourceLibrary>,
}

impl HumeLibrary {
    /// The members of the name scripts import the library by: its source
    /// library's when it has one, its library of natives' otherwise.
    pub(super) fn name(&self) -> &'static [&'static str] {
        self.source
            .as_ref()
            .map_or(self.natives, |source| source.name)
    }

    /// Every name a script imports from the library: its exported natives,
    /// then what its Scheme defines.
    pub(super) fn exported_names(&self) -> impl Iterator<Item = &'static str> {
        let scheme = self.source.iter().flat_map(|source| source.scheme_exports);
        self.exported
            .iter()
            .flat_map(|table| table.iter().map(Native::name))
            .chain(scheme.copied())
    }
}

/// Every library HUME provides.
pub(super) const LIBRARIES: &[HumeLibrary] = &[
    HumeLibrary {
        natives: fs::NAME,
        exported: &[fs::NATIVES],
        private: &[],
        source: Some(SourceLibrary {
            name: fs::SOURCE_NAME,
            scheme_exports: &["read-data-file"],
            text: include_str!("libraries/fs.scm"),
        }),
    },
    HumeLibrary {
        natives: platform::NAME,
        exported: &[platform::NATIVES],
        private: &[],
        source: None,
    },
    HumeLibrary {
        natives: process::NAME,
        exported: &[process::NATIVES],
        private: &[],
        source: None,
    },
    HumeLibrary {
        natives: text::NAME,
        exported: &[text::NATIVES],
        private: &[],
        source: None,
    },
    HumeLibrary {
        natives: editor::NAME,
        exported: &[
            editor::messages::NATIVES,
            editor::settings::NATIVES,
            editor::keys::NATIVES,
            editor::registers::NATIVES,
            editor::hooks::NATIVES,
            editor::timers::NATIVES,
            editor::buffers::NATIVES,
            editor::commands::NATIVES,
            editor::plugins::NATIVES,
            editor::edits::NATIVES,
            editor::syntax::NATIVES,
            editor::completion::NATIVES,
            editor::decorations::NATIVES,
            editor::lsp::NATIVES,
            editor::ui::NATIVES,
        ],
        private: &[
            editor::commands::PRIVATE,
            editor::plugins::PRIVATE,
            editor::edits::PRIVATE,
            editor::ui::PRIVATE,
        ],
        source: Some(SourceLibrary {
            name: editor::SOURCE_NAME,
            scheme_exports: &[
                "debounce",
                "debounce-by",
                "call!",
                "load-plugin!",
                "paste-text!",
                "live-picker!",
                "picker-command-source",
            ],
            text: include_str!("libraries/editor.scm"),
        }),
    },
];

/// Whether a HUME library exports `name`: the name `command-exists?`
/// answers for without evaluating it.
pub(super) fn exported(name: &str) -> bool {
    LIBRARIES
        .iter()
        .any(|library| library.exported_names().any(|exported| exported == name))
}

/// The text of the `define-library` of `library`'s source library, which
/// imports its library of natives and exports every name it
/// [exports](HumeLibrary::exported_names). `None` for a library with no
/// source.
pub(super) fn source(library: &HumeLibrary) -> Option<String> {
    let source = library.source.as_ref()?;
    Some(format!(
        "(define-library ({})\n(import ({}))\n(export {})\n{})",
        source.name.join(" "),
        library.natives.join(" "),
        library.exported_names().collect::<Vec<_>>().join(" "),
        source.text
    ))
}

/// An error with `message` and no irritants.
pub(super) fn raise(message: String) -> Error {
    Error::new(message, Vec::new())
}

/// Whether the call supplied the parameter whose flag is `arguments[flag]`,
/// the boolean after the value of each optional and named parameter.
fn supplied(arguments: &[Value], flag: usize) -> bool {
    matches!(arguments[flag], Value::Bool(true))
}

/// A keyword a call may leave out.
const fn keyword(name: &'static str) -> NamedParameter {
    NamedParameter {
        name,
        required: false,
    }
}

/// A list of `strings`.
fn string_list(heap: &mut Heap, strings: Vec<String>) -> Value {
    convert::script_value(
        heap,
        ScriptValue::List(strings.into_iter().map(ScriptValue::String).collect()),
    )
}

/// `text`, or `#f` for none.
fn string_or_absent(heap: &mut Heap, text: Option<String>) -> Value {
    convert::script_value(heap, text.map_or(ScriptValue::ABSENT, ScriptValue::String))
}

/// The text of `path`, or `#f` for none.
fn text_or_absent(heap: &mut Heap, path: Option<&Path>) -> Value {
    string_or_absent(heap, path.map(|path| path.to_string_lossy().into_owned()))
}

/// The error a refused filesystem function raises: a failed filesystem
/// operation is a file error.
fn raise_fs(error: FsError) -> Error {
    match error {
        FsError::File(message) => Error::file(message, Vec::new()),
        FsError::Other(message) => raise(message),
    }
}

/// Defines the library of natives of each of `libraries` in `interpreter`.
pub(super) fn define(interpreter: &mut Interpreter<ScriptEmbedding>, libraries: &[HumeLibrary]) {
    for library in libraries {
        let name: Vec<LibraryNamePart> = library
            .natives
            .iter()
            .map(|part| LibraryNamePart::Identifier((*part).into()))
            .collect();
        let natives: Vec<Native<ScriptEmbedding>> = library
            .exported
            .iter()
            .chain(library.private)
            .flat_map(|table| table.iter().copied())
            .collect();
        interpreter.define_library(&name, &natives);
    }
}

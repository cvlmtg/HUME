//! The libraries of natives HUME defines on a [`SchemeHost`](super::SchemeHost).

use std::path::Path;

use hume_scheme::{
    Bound, BoundNative, Error, Heap, Interpreter, LibraryNamePart, NamedParameter, Parameters,
    Value, provided_libraries,
};

use super::HostNative;
use super::convert::string_list;
use super::{RuntimeFile, ScriptCtx, ScriptEmbedding, convert};
use crate::procedures::fs::FsError;

/// A native function that refuses, with the text of
/// [`SessionHost::check_live`](crate::session_host::SessionHost::check_live),
/// where the session has no live editor state, and otherwise runs
/// `function`: for a native that reaches no live state through the host and
/// still acts on the running editor, which a config's top level has none of.
/// A native that reaches live state needs none, since the host's live gates
/// refuse it. The check runs before `function` decodes an argument. It is a
/// [`NativeFn`](hume_scheme::NativeFn) or a [`SpecFn`] as `function` is.
macro_rules! cmd {
    ($function:path) => {
        |ctx, heap, arguments| {
            ctx.host
                .check_live()
                .map_err($crate::scheme_host::libraries::raise)?;
            $function(ctx, heap, arguments)
        }
    };
}

/// [`cmd!`] for a `config` call: it refuses, with the text of
/// [`RunState::require_config`](crate::run_state::RunState::require_config),
/// where the session is a command body.
macro_rules! config {
    ($function:path) => {
        |ctx, heap, arguments| {
            $crate::run_state::RunState::require_config(ctx)
                .map_err($crate::scheme_host::libraries::raise)?;
            $function(ctx, heap, arguments)
        }
    };
}

pub(super) mod editor;
pub(super) mod fs;
pub(super) mod install;
pub(super) mod platform;
pub(super) mod process;
pub(super) mod text;

/// Where the declarations of a [`SourceLibrary`] are.
pub(super) enum SourceText {
    /// Compiled into HUME.
    Embedded(&'static str),
    /// The file `scheme/<name>.scm` of the runtime directory, `<name>` the
    /// last member of the library's name, which
    /// [`SchemeHost::eval_runtime`](super::SchemeHost::eval_runtime) loads.
    /// `after` is the runtime script that runs before it, if its
    /// declarations need one.
    Runtime { after: Option<&'static str> },
}

/// The source library a [`HumeLibrary`] has, whose procedures are written in
/// Scheme.
pub(super) struct SourceLibrary {
    /// The members of the library's name, each an identifier.
    pub(super) name: &'static [&'static str],
    /// Its declarations: the imports, the exports of what its Scheme
    /// defines and the `begin` that follow the `define-library` header.
    pub(super) text: SourceText,
}

/// The library of natives a [`HumeLibrary`] has.
pub(super) struct NativeLibrary {
    /// The members of the library's name.
    pub(super) name: &'static [&'static str],
    /// The natives scripts can import.
    pub(super) exported: &'static [&'static [HostNative]],
    /// The natives only the source library imports.
    pub(super) private: &'static [&'static [HostNative]],
}

/// What a [`HumeLibrary`] is made of.
pub(super) enum LibraryParts {
    /// A library of natives.
    Natives(NativeLibrary),
    /// A source library.
    Source(SourceLibrary),
    /// A source library over a library of natives.
    Both {
        natives: NativeLibrary,
        source: SourceLibrary,
    },
}

/// Which scripts find a library's names bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Import {
    /// `init.scm` and every plugin, with no import of their own.
    Always,
    /// The scripts that import the library by name.
    OnRequest,
}

/// One library HUME provides.
pub(super) struct HumeLibrary {
    parts: LibraryParts,
    import: Import,
}

impl HumeLibrary {
    /// A library every script finds imported.
    pub(super) const fn new(parts: LibraryParts) -> Self {
        Self {
            parts,
            import: Import::Always,
        }
    }

    /// The library as one a script imports by name.
    pub(super) const fn on_request(self) -> Self {
        Self {
            parts: self.parts,
            import: Import::OnRequest,
        }
    }

    pub(super) fn natives(&self) -> Option<&NativeLibrary> {
        match &self.parts {
            LibraryParts::Natives(natives) | LibraryParts::Both { natives, .. } => Some(natives),
            LibraryParts::Source(_) => None,
        }
    }

    pub(super) fn source(&self) -> Option<&SourceLibrary> {
        match &self.parts {
            LibraryParts::Source(source) | LibraryParts::Both { source, .. } => Some(source),
            LibraryParts::Natives(_) => None,
        }
    }

    /// The members of the name scripts import the library by: its source
    /// library's when it has one, its library of natives' otherwise.
    pub(super) fn name(&self) -> &'static [&'static str] {
        match &self.parts {
            LibraryParts::Source(source) | LibraryParts::Both { source, .. } => source.name,
            LibraryParts::Natives(natives) => natives.name,
        }
    }

    /// The natives the library exports.
    pub(super) fn native_names(&self) -> impl Iterator<Item = &'static str> {
        self.natives()
            .into_iter()
            .flat_map(|natives| natives.exported)
            .flat_map(|table| table.iter().map(HostNative::name))
    }

    /// The runtime file the library's declarations are in, `None` for a
    /// library compiled into HUME.
    pub(super) fn runtime_file(&self) -> Option<&'static str> {
        let source = self.source()?;
        match source.text {
            SourceText::Runtime { .. } => source.name.last().copied(),
            SourceText::Embedded(_) => None,
        }
    }

    /// The runtime files HUME evaluates for the library, in order: the
    /// script its declarations need, then its own file. None for a library
    /// compiled into HUME.
    pub(super) fn runtime_files(&self) -> impl Iterator<Item = RuntimeFile> + use<> {
        let script = match self.source().map(|source| &source.text) {
            Some(SourceText::Runtime { after }) => *after,
            Some(SourceText::Embedded(_)) | None => None,
        };
        script
            .map(RuntimeFile::Script)
            .into_iter()
            .chain(self.runtime_file().map(RuntimeFile::Library))
    }

    /// The import set that loads the library into a script: all of its
    /// names when every script finds them bound, none of them when a script
    /// imports them by name.
    pub(super) fn import_set(&self) -> String {
        let name = format!("({})", self.name().join(" "));
        match self.import {
            Import::Always => name,
            Import::OnRequest => format!("(only {name})"),
        }
    }
}

/// A library of natives with no source library.
const fn natives_only(
    name: &'static [&'static str],
    exported: &'static [&'static [HostNative]],
) -> HumeLibrary {
    HumeLibrary::new(LibraryParts::Natives(NativeLibrary {
        name,
        exported,
        private: &[],
    }))
}

/// The library `name` whose declarations are a runtime file, loaded after
/// the runtime script `after` when it names one.
const fn runtime(name: &'static [&'static str], after: Option<&'static str>) -> HumeLibrary {
    HumeLibrary::new(LibraryParts::Source(SourceLibrary {
        name,
        text: SourceText::Runtime { after },
    }))
}

/// Every library HUME provides. A runtime library comes after the libraries
/// its declarations import.
pub(super) const LIBRARIES: &[HumeLibrary] = &[
    HumeLibrary::new(LibraryParts::Both {
        natives: NativeLibrary {
            name: fs::NAME,
            exported: &[fs::NATIVES],
            private: &[],
        },
        source: SourceLibrary {
            name: fs::SOURCE_NAME,
            text: SourceText::Embedded(include_str!("libraries/fs.scm")),
        },
    }),
    HumeLibrary::new(LibraryParts::Both {
        natives: NativeLibrary {
            name: install::NAME,
            exported: &[install::NATIVES],
            private: &[install::PRIVATE],
        },
        source: SourceLibrary {
            name: install::SOURCE_NAME,
            text: SourceText::Embedded(include_str!("libraries/install.scm")),
        },
    })
    .on_request(),
    natives_only(platform::NAME, &[platform::NATIVES]),
    natives_only(process::NAME, &[process::NATIVES]),
    natives_only(text::NAME, &[text::NATIVES]),
    HumeLibrary::new(LibraryParts::Both {
        natives: NativeLibrary {
            name: editor::NAME,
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
                editor::hooks::PRIVATE,
                editor::host::PRIVATE,
                editor::messages::PRIVATE,
                editor::syntax::PRIVATE,
                editor::ui::PRIVATE,
            ],
        },
        source: SourceLibrary {
            name: editor::SOURCE_NAME,
            text: SourceText::Embedded(include_str!("libraries/editor.scm")),
        },
    }),
    runtime(&["hume", "prelude"], None),
    runtime(&["hume", "shells"], None).on_request(),
    // Its body registers the installed grammars, for the languages
    // `languages.scm` defines.
    runtime(&["hume", "grammars"], Some("languages")).on_request(),
];

/// Whether `source` is the name a report gives the code of a source library
/// compiled into HUME, as [`library_source`](super::resolvers::library_source)
/// names it.
pub(super) fn embedded_source(source: &str) -> bool {
    LIBRARIES
        .iter()
        .filter(|library| library.source().is_some() && library.runtime_file().is_none())
        .any(|library| source == source_name(library))
}

/// The name a report gives the code of `library`'s source library: its
/// name written as a list.
pub(super) fn source_name(library: &HumeLibrary) -> String {
    format!("({})", library.name().join(" "))
}

/// A library name as the parts an import set holds.
fn name_parts(name: &[&str]) -> Vec<LibraryNamePart> {
    name.iter()
        .map(|part| LibraryNamePart::Identifier((*part).into()))
        .collect()
}

/// What a script finds loaded: the libraries `hume-scheme` provides besides
/// R7RS-small, the libraries compiled into HUME, and the runtime libraries
/// that loaded. It finds the names of all but the libraries it imports on
/// request bound.
///
/// Each method that changes the layers takes the interpreter, which a
/// native never holds, so the layers a run lends its natives stay as they
/// are while the natives run.
pub(crate) struct Layers {
    libraries: &'static [HumeLibrary],
    /// The runtime file of each runtime library that loaded.
    loaded: Vec<&'static str>,
    /// What each of `libraries`, in order, exports, as the interpreter
    /// loaded it: `None` until an import has loaded it.
    exports: Vec<Option<Vec<String>>>,
}

impl Layers {
    /// The layers of `libraries`, none of them loaded yet.
    pub(super) fn new(libraries: &'static [HumeLibrary]) -> Self {
        Self {
            libraries,
            loaded: Vec::new(),
            exports: vec![None; libraries.len()],
        }
    }

    /// The libraries of HUME a script can import now.
    fn available(&self) -> impl Iterator<Item = &'static HumeLibrary> + '_ {
        self.libraries.iter().filter(|library| {
            library
                .runtime_file()
                .is_none_or(|file| self.loaded.contains(&file))
        })
    }

    /// The text of the declaration that loads every layer and imports the
    /// names of those every script finds bound.
    pub(super) fn import_text(&self) -> String {
        let provided = provided_libraries().map(|name| {
            let parts: Vec<String> = name
                .iter()
                .map(|part| match part {
                    LibraryNamePart::Identifier(name) => name.to_string(),
                    LibraryNamePart::Integer(n) => n.to_string(),
                })
                .collect();
            format!("({})", parts.join(" "))
        });
        let sets: Vec<String> = provided
            .chain(self.available().map(HumeLibrary::import_set))
            .collect();
        format!("(import {})", sets.join(" "))
    }

    /// Every name a script imports from `library`, none before an import
    /// has loaded it.
    pub(super) fn exported_names(
        &self,
        library: &'static HumeLibrary,
    ) -> impl Iterator<Item = &str> {
        self.libraries
            .iter()
            .position(|known| known.name() == library.name())
            .and_then(|at| self.exports[at].as_deref())
            .unwrap_or_default()
            .iter()
            .map(String::as_str)
    }

    /// Whether a library of HUME a script can import exports `name`,
    /// imported for every script or on request: the name `name-exists?`
    /// answers for without evaluating it.
    pub(super) fn exports(&self, name: &str) -> bool {
        self.available().any(|library| {
            self.exported_names(library)
                .any(|exported| exported == name)
        })
    }

    /// The runtime library whose declarations are the runtime file `file`.
    pub(super) fn runtime_library(&self, file: &str) -> Option<&'static HumeLibrary> {
        self.libraries
            .iter()
            .find(|library| library.runtime_file() == Some(file))
    }

    /// Makes the runtime library of `file`, which `interpreter` loaded, a
    /// layer.
    pub(super) fn add_runtime(
        &mut self,
        file: &'static str,
        interpreter: &Interpreter<ScriptEmbedding>,
    ) {
        if !self.loaded.contains(&file) {
            self.loaded.push(file);
        }
        self.record_loaded(interpreter);
    }

    /// Records the exports of each library `interpreter` has loaded since
    /// the last call.
    pub(super) fn record_loaded(&mut self, interpreter: &Interpreter<ScriptEmbedding>) {
        for (library, exports) in self.libraries.iter().zip(&mut self.exports) {
            if exports.is_none() {
                *exports = interpreter
                    .library_exports(&name_parts(library.name()))
                    .map(|names| names.map(str::to_owned).collect());
            }
        }
    }
}

/// `text` as an R7RS string literal.
pub(crate) fn string_literal(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The text of the `define-library` of `library`'s source library, which
/// imports its library of natives and exports its
/// [natives](HumeLibrary::native_names); its own declarations export what
/// its Scheme defines. The declarations of a runtime
/// library are included from its file under `runtime`, so a report names a
/// position in that file. `None` for a library with no source, and for a
/// runtime library with no runtime directory.
pub(super) fn source(library: &HumeLibrary, runtime: Option<&Path>) -> Option<String> {
    let source = library.source()?;
    let import = library
        .natives()
        .map(|natives| format!("(import ({}))\n", natives.name.join(" ")))
        .unwrap_or_default();
    let declarations = match (&source.text, library.runtime_file()) {
        (SourceText::Embedded(text), _) => (*text).to_owned(),
        (SourceText::Runtime { .. }, file) => {
            let path = runtime_file_path(runtime?, file?);
            format!(
                "(include-library-declarations {})",
                string_literal(&path.to_string_lossy())
            )
        }
    };
    let natives: Vec<&str> = library.native_names().collect();
    let export = if natives.is_empty() {
        String::new()
    } else {
        format!("(export {})\n", natives.join(" "))
    };
    Some(format!(
        "(define-library ({})\n{import}{export}{declarations})",
        source.name.join(" "),
    ))
}

/// The path of the runtime file `file` under the runtime directory
/// `runtime`.
pub(super) fn runtime_file_path(runtime: &Path, file: &str) -> std::path::PathBuf {
    runtime.join("scheme").join(format!("{file}.scm"))
}

/// An error with `message` and no irritants.
pub(super) fn raise(message: String) -> Error {
    Error::new(message, Vec::new())
}

/// A call's arguments as a native that takes parameters reads them: each
/// required one, then each optional and each named one in declaration
/// order, `None` when the call left it out. The counts are those of the
/// native's [`Spec`], so a native destructures them whole.
pub(super) struct Arguments<const R: usize, const O: usize, const N: usize> {
    // scheme-value-transient: a native's arguments, dropped before it returns.
    pub(super) required: [Value; R],
    // scheme-value-transient: a native's arguments, dropped before it returns.
    pub(super) optional: [Option<Value>; O],
    // scheme-value-transient: a native's arguments, dropped before it returns.
    pub(super) named: [Option<Value>; N],
}

/// The function of a native that takes parameters.
pub(super) type SpecFn<const R: usize, const O: usize, const N: usize> =
    for<'c> fn(&mut ScriptCtx<'c>, &mut Heap, Arguments<R, O, N>) -> Result<Value, Error>; // scheme-value-transient: a function type holds no value.

/// A native that takes `R` required arguments, `O` optional ones and the
/// named ones `named` declares, and its function, which reads them as one
/// [`Arguments`] of the same counts. The interpreter binds a call's
/// keywords as it binds a closure's, so an editor function that takes
/// keyword arguments is defined in Scheme only when it calls a procedure
/// back.
pub(super) struct Spec<const R: usize, const O: usize, const N: usize> {
    pub(super) named: &'static [NamedParameter; N],
    pub(super) function: SpecFn<R, O, N>,
}

/// A [`Spec`] of required and named parameters only.
pub(super) type Keyed<const R: usize, const N: usize> = Spec<R, 0, N>;

impl<const R: usize, const O: usize, const N: usize> BoundNative<ScriptEmbedding>
    for Spec<R, O, N>
{
    fn parameters(&self) -> Parameters {
        Parameters {
            required: R,
            optional: O,
            named: self.named,
            rest: false,
        }
    }

    fn call(
        &self,
        context: &mut ScriptCtx<'_>,
        heap: &mut Heap,
        arguments: Bound<'_>,
    ) -> Result<Value, Error> {
        let required = arguments.required();
        let arguments = Arguments {
            required: std::array::from_fn(|index| required[index]),
            optional: std::array::from_fn(|index| arguments.optional(index)),
            named: std::array::from_fn(|index| arguments.named(index)),
        };
        (self.function)(context, heap, arguments)
    }
}

/// The value of a parameter, `#f` when the call left it out: for one whose
/// `#f` means the same as its absence.
fn or_false(slot: Option<Value>) -> Value {
    slot.unwrap_or(convert::ABSENT)
}

/// A keyword a call may leave out.
const fn keyword(name: &'static str) -> NamedParameter {
    NamedParameter {
        name,
        required: false,
    }
}

/// `text`, or `#f` for none.
fn string_or_absent(heap: &mut Heap, text: Option<String>) -> Value {
    text.map_or(convert::ABSENT, |text| convert::string(heap, text))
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

/// Defines the library of natives of each of `libraries` that has one in
/// `interpreter`.
pub(super) fn define(interpreter: &mut Interpreter<ScriptEmbedding>, libraries: &[HumeLibrary]) {
    for library in libraries.iter().filter_map(HumeLibrary::natives) {
        let natives: Vec<HostNative> = library
            .exported
            .iter()
            .chain(library.private)
            .flat_map(|table| table.iter().copied())
            .collect();
        interpreter.define_library(&name_parts(library.name), &natives);
    }
}

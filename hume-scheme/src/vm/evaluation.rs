//! Evaluation frames: how the VM imports, so that the work reaches the
//! interpreter's top-level state from a round of a frame on the VM's
//! stacks, never from a run of its own.
//!
//! An evaluation frame's slots are its job's values, laid out as the job's
//! variant says. The activation holds the job, with what the job keeps in
//! Rust state. A collection does not trace that state, so a heap value the
//! job keeps there is a part of a value the job roots, and an environment
//! it names is a value of one of its slots. A round first cuts the stack
//! back to those slots, so whatever an awaited call delivered is dropped
//! and the frame awaits any number of values. A text frame first moves the
//! value its last form delivered to its value slot.
//!
//! An import frame's slots are the import sets of a declaration, then the
//! environment they import into. Its round imports each set in order: it
//! finds the library the set names and binds each name the set yields in
//! the environment, then delivers the unspecified value. An environment
//! that does not rebind a name stops the import at a name two sets bind
//! differently. The frame keeps where each set is in the source, and a
//! backtrace places it at the set in progress.
//!
//! An import of a library that is not loaded and that the resolver
//! supplies loads it first. The import round reads the library's source,
//! which must be one `define-library` of that name, and starts a library
//! frame above itself. The library frame's one slot is the library's
//! environment. It keeps the form rooted, what is left of each list of
//! declarations, body forms or file names it is in, and the mark that the
//! library is being loaded, which drops however the frame ends. Its rounds
//! process the declarations in order: an `export` declaration is recorded,
//! an `import` declaration starts an import frame above it, and each form
//! of a `begin` declaration is compiled once the form before it has run,
//! and called above it. An `include` or `include-ci` declaration starts a
//! text frame above it for each file, as `load` does, and an
//! `include-library-declarations` declaration reads its files and
//! processes what they hold in place of the declaration, as a
//! `cond-expand` declaration processes the declarations of the clause it
//! selects. A file that is the source of a list being processed is
//! refused. With nothing left, the frame reads the binding each
//! export names, seals the environment, enters the library among the
//! loaded ones and delivers the unspecified value, and the import round
//! goes on with the same set. A backtrace places the frame at the
//! declaration or form in progress.
//!
//! A call of `environment` starts a frame whose slots are its arguments,
//! then a new environment. Its round imports them as an import frame's
//! does, then seals the environment and delivers it.
//! A call of `eval` starts a frame whose slots are the datum and the
//! environment. Its one round compiles the datum there and calls the
//! procedure that runs it in the frame's place, so the datum's values are
//! the call's. In the interaction environment a datum that is an import
//! declaration makes the frame an import frame instead.
//!
//! A call of `load` starts a frame whose slots are the file name and, when
//! the call passes one, the environment. Its first round asks the include
//! resolver for the file, and the frame becomes a text frame of the file.
//!
//! A text frame's slots are its environment, then the value of its last
//! form, and it keeps the text's name and the reader of its text. Each
//! round reads the next datum, compiles it, and calls the procedure that
//! runs it above the frame, so each form is compiled after the one before
//! it has run. Where the text's rule takes import declarations, a datum
//! that is one starts an import frame above it instead. The text frame of
//! a source an embedder evaluates, the outermost frame of its run, delivers
//! the value of its last form once it has read the whole text, or the
//! unspecified value when the text has no form or ends with an import
//! declaration. The frame of `load` or of an include delivers the
//! unspecified value.
//!
//! A frame a call started in the place of the calling frame keeps the call
//! it replaced, which a backtrace shows for a frame with no source of its
//! own.

use std::collections::hash_map;
use std::rc::Rc;
use std::vec;

use rustc_hash::FxHashMap;

use super::room::{Place, Start};
use super::stacks::{Activation, Protocol, Stacks};
use super::{Site, Vm};
use crate::compiler::{
    CondExpandRefusal, Environment, ImportConflict, Imports, Origin, TopLevelForm, compile,
    select_declarations, top_level_form,
};
use crate::error::{Error, Halt, Location};
use crate::heap::{ClosureHandle, EnvironmentHandle, Heap, Rooted};
use crate::library::{Found, ImportSet, Library, LibraryName, Loading, import_declaration};
use crate::lists::elements;
use crate::reader::{Reader, SpanTable, Suspended};
use crate::symbol::{Symbol, SymbolTable};
use crate::toplevel::{Reading, TopLevel, filenames, read_data};
use crate::value::Value;

/// An evaluation frame's activation.
pub(super) struct Evaluating {
    job: Job,
    /// The call the frame took the place of, if any.
    site: Option<Site>,
    /// The locations of the error the frame's round returned, which only a
    /// round that reads or compiles source carries, innermost first; empty
    /// until a round errs, and a frame whose round erred never runs again.
    raised: Vec<Location>,
}

/// A call that runs in an evaluation frame: of `eval`, `environment` or
/// `load`.
#[derive(Clone, Copy)]
pub(super) enum EvaluationCall {
    Eval,
    Environment,
    Load,
}

/// What an evaluation frame does, which says what its slots are.
pub(super) enum Job {
    /// An import declaration: where each of its sets is. Its slots are the
    /// sets, then the environment they import into.
    Import {
        sets: Box<[Location]>,
        importing: Importing,
    },
    /// A call of `environment`, with `sets` arguments. Its slots are the
    /// arguments, then the new environment they import into.
    Environment { sets: usize, importing: Importing },
    /// A call of `eval`. Its slots are the datum and the environment.
    Eval,
    /// A call of `load`, before it has the file. Its slots are the file
    /// name, then the environment when `environment_given`.
    Load { environment_given: bool },
    /// A text of top-level forms. Its slots are its environment, then the
    /// value of its last form.
    Text(Text),
    /// A library loading from its source. Its one slot is the library's
    /// environment.
    Library(LibraryLoad),
}

impl Job {
    /// How many slots the frame of the job owns.
    fn slots(&self) -> usize {
        match self {
            Self::Import { sets, .. } => sets.len() + 1,
            Self::Environment { sets, .. } => sets + 1,
            Self::Eval => 2,
            Self::Load { environment_given } => 1 + usize::from(*environment_given),
            Self::Text(_) => 2,
            Self::Library(_) => 1,
        }
    }
}

/// Where the import of a frame's sets is: the index of the set in
/// progress, and the environment the sets import into, which the frame's
/// last slot holds.
#[derive(Clone, Copy)]
pub(super) struct Importing {
    at: usize,
    environment: EnvironmentHandle,
}

/// A library an import loads first: its name, and the name and the text of
/// the source the resolver supplied for it.
struct Unloaded {
    name: LibraryName,
    source: String,
    text: String,
}

/// A library loading from its source, R7RS §5.6.1: "(define-library
/// ⟨library name⟩ ⟨library declaration⟩ ...)".
pub(super) struct LibraryLoad {
    /// The library's name as the form writes it, a part of the form.
    name: Value,
    /// The library's environment, which the frame's slot holds.
    environment: EnvironmentHandle,
    /// Keeps the library among those being loaded while the frame lives.
    loading: Loading,
    /// Keeps the `define-library` form alive, which `name` and the items of
    /// every cursor are parts of.
    _form: Rooted,
    /// What each export spec read so far exports, in order.
    exports: Vec<Exported>,
    /// What is left of each list of items being processed, innermost last.
    cursors: Vec<Cursor>,
    /// Where the item in progress is.
    at: Location,
}

/// What a library frame's round goes on with once it has processed the
/// items that run no code.
enum Step {
    /// The library is complete and among the loaded ones.
    Loaded,
    /// The body forms of the file `source`, whose text is `contents`, read
    /// folded when `fold_case`.
    Include {
        source: String,
        contents: String,
        fold_case: bool,
    },
    /// The import sets of an import declaration, each with where it is.
    Import(Vec<(Value, Location)>),
    /// The procedure that runs a body form.
    Run(ClosureHandle),
}

/// What one export spec exports: the binding `internal` names in the
/// library, under the name `external`.
struct Exported {
    internal: Symbol,
    external: Symbol,
    /// Where the `export` declaration is.
    at: Location,
}

/// What is left of one list of a library's items, with the source they
/// were read from and the spans the reader recorded for them.
struct Cursor {
    kind: Items,
    items: vec::IntoIter<Value>,
    spans: Rc<SpanTable>,
    /// The file the items were read from.
    reading: Reading,
    /// Keeps `items` alive when they are no part of the library's form: a
    /// declaration read from a file.
    _keeps: Option<Rooted>,
}

#[derive(Clone, Copy)]
enum Items {
    /// Library declarations.
    Declarations,
    /// The forms of a `begin` declaration: the library's body.
    Body,
    /// The file names of an include declaration.
    Files(Included),
}

/// What an include declaration stands for.
#[derive(Clone, Copy)]
enum Included {
    /// `include` and `include-ci`: body forms, read folded when `fold_case`.
    Body { fold_case: bool },
    /// `include-library-declarations`: declarations.
    Declarations,
}

/// A text of top-level forms and how far it has been read: a source an
/// embedder evaluates, or the file a `load` or a library's `include` does.
pub(crate) struct Text {
    /// The environment the forms are evaluated in, which the frame's first
    /// slot holds.
    environment: EnvironmentHandle,
    /// The name of the text: the one its embedder gave it, or the one the
    /// include resolver gave the file.
    source: Rc<str>,
    reader: Suspended,
    /// Where the text's import declarations may be.
    imports: Imports,
    delivered: Delivered,
}

/// What a text frame delivers once it has read the whole text.
#[derive(Clone, Copy)]
enum Delivered {
    /// The value of its last form: a source an embedder evaluates.
    Last,
    /// The unspecified value: a file `load` or an include evaluates.
    Unspecified,
}

impl Text {
    /// The index of the slot that holds the value of the text's last form.
    const VALUE: usize = 1;

    /// The forms of `source`, named `name`, which an embedder evaluates in
    /// `environment` with import declarations where `imports` says, for the
    /// value of the last one.
    pub(crate) fn forms(
        environment: EnvironmentHandle,
        name: &str,
        source: &str,
        imports: Imports,
    ) -> Self {
        Self {
            environment,
            source: Rc::from(name),
            reader: Suspended::new(Rc::from(source), false),
            imports,
            delivered: Delivered::Last,
        }
    }

    /// The text `contents` of the file `source`, which `load` or an include
    /// evaluates in `environment` for its effects, read as if it began with
    /// `#!fold-case` when `fold_case` is set, with import declarations where
    /// `imports` says.
    fn file(
        environment: EnvironmentHandle,
        source: String,
        contents: String,
        fold_case: bool,
        imports: Imports,
    ) -> Self {
        Self {
            environment,
            source: Rc::from(source),
            reader: Suspended::new(Rc::from(contents), fold_case),
            imports,
            delivered: Delivered::Unspecified,
        }
    }

    /// The next form of the text, read and made a top-level form, or `None`
    /// when only intertoken space is left and the text has the import
    /// declarations its rule asks for.
    fn next_form(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        top: &mut TopLevel,
    ) -> Result<Option<TopLevelForm>, Error> {
        let Some(datum) = self
            .reader
            .read_next(heap, symbols)
            .map_err(|error| Error::read(error, &self.source))?
        else {
            self.imports.finish(&self.source)?;
            return Ok(None);
        };
        let origin = Origin::Text {
            spans: self.reader.spans(),
            source: &self.source,
        };
        top_level_form(
            heap,
            datum,
            origin,
            top,
            self.environment,
            symbols,
            &mut self.imports,
        )
        .map(Some)
    }
}

impl Evaluating {
    /// The call the frame took the place of, if any.
    pub(super) fn site(&self) -> Option<Site> {
        self.site.clone()
    }

    /// The locations of the error the frame's round returned.
    pub(super) fn raised(&self) -> &[Location] {
        &self.raised
    }

    /// Where the frame's work in progress is, if it has a place of its
    /// own: the import set of a declaration or the item of a library in
    /// progress.
    pub(super) fn location(&self) -> Option<Location> {
        match &self.job {
            Job::Import { sets, importing } => Some(sets[importing.at].clone()),
            Job::Library(load) => Some(load.at.clone()),
            Job::Environment { .. } | Job::Eval | Job::Load { .. } | Job::Text(_) => None,
        }
    }
}

impl Vm {
    /// Evaluates the forms of `text`: a run whose outermost frame is the
    /// text's frame, whose value is the text's.
    pub(crate) fn run_text(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        top: &mut TopLevel,
        text: Text,
    ) -> Result<Value, Halt> {
        let started = self
            .admit(Place::Above)
            .map(|start| self.text_frame(text, start));
        self.complete(heap, symbols, top, started)
    }

    /// Starts the frame of `text`, as `start` admitted it, once its operator
    /// slot and its slots are pushed.
    fn text_frame(&mut self, text: Text, start: Start) {
        self.push_operator_slot();
        self.push_text_slots(&text);
        self.evaluating_frame(Job::Text(text), None, start);
    }

    /// Starts the frame that imports the import sets `sets`, each with
    /// where it is, into `environment`, as `start` admitted it, once its
    /// operator slot and its slots are pushed.
    fn import_frame(
        &mut self,
        environment: EnvironmentHandle,
        sets: Vec<(Value, Location)>,
        start: Start,
    ) {
        self.push_operator_slot();
        let job = self.push_import_slots(environment, sets);
        self.evaluating_frame(job, None, start);
    }

    /// Pushes the slots of an import frame, the import sets `sets` then
    /// `environment`, and returns its job.
    fn push_import_slots(
        &mut self,
        environment: EnvironmentHandle,
        sets: Vec<(Value, Location)>,
    ) -> Job {
        let (values, locations): (Vec<Value>, Vec<Location>) = sets.into_iter().unzip();
        let values = values.into_iter().chain([Value::Environment(environment)]);
        self.stacks.extend(values);
        Job::Import {
            sets: locations.into_boxed_slice(),
            importing: Importing { at: 0, environment },
        }
    }

    /// Pushes the slots of the frame of `text`: its environment, then the
    /// value of its last form, unspecified until a form delivers one.
    fn push_text_slots(&mut self, text: &Text) {
        self.stacks.push(Value::Environment(text.environment));
        self.stacks.push(Value::Unspecified);
    }

    /// Pushes the operator slot of a frame no call made, which the frame's
    /// value takes.
    fn push_operator_slot(&mut self) {
        self.stacks.push(Value::Unspecified);
    }

    /// Starts the evaluation frame of `job`, whose slots are on top of the
    /// stack, as `start` admitted it. `site` is the call, when the frame
    /// takes the place of the frame that made it.
    fn evaluating_frame(&mut self, job: Job, site: Option<Site>, start: Start) {
        let base = self.stacks.height() - job.slots();
        let evaluating = Evaluating {
            job,
            site,
            raised: Vec::new(),
        };
        let activation = Activation::Protocol(Protocol::Evaluating(Box::new(evaluating)));
        self.start(base, activation, start);
    }

    /// Runs one round of the running frame, an evaluation frame whose
    /// slots start at the stack index `base`. The locations of an error the
    /// round returns move to the frame, which a backtrace lists ahead of
    /// the frame's place.
    pub(super) fn evaluation_round(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        top: &mut TopLevel,
        base: usize,
    ) -> Result<(), Error> {
        self.job_round(heap, symbols, top, base)
            .map_err(|mut error| {
                let raised = error.take_backtrace();
                if !raised.is_empty() {
                    // A round reads and compiles before it starts a frame, so
                    // the frame that erred is the running one.
                    running_evaluation(&mut self.stacks).raised = raised;
                }
                error
            })
    }

    /// Runs one round of the job of the running frame, an evaluation frame
    /// whose slots start at the stack index `base`.
    fn job_round(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        top: &mut TopLevel,
        base: usize,
    ) -> Result<(), Error> {
        let job = &running_evaluation(&mut self.stacks).job;
        let (slots, text) = (job.slots(), matches!(job, Job::Text(_)));
        if text && self.stacks.height() > base + slots {
            self.stacks[base + Text::VALUE] = self.stacks[base + slots];
        }
        self.stacks.cut_values(base + slots);
        let (evaluating, values) = running_evaluation_and_values(&mut self.stacks);
        let slots = &values[base..];
        match &mut evaluating.job {
            Job::Import { sets, importing } => {
                match import_sets(heap, symbols, top, &slots[..sets.len()], importing)? {
                    Some(unloaded) => self.library_frame(heap, symbols, top, unloaded),
                    None => {
                        self.stacks.push(Value::Unspecified);
                        self.finish(heap, 1)
                    }
                }
            }
            Job::Environment { sets, importing } => {
                let environment = importing.environment;
                match import_sets(heap, symbols, top, &slots[..*sets], importing)? {
                    Some(unloaded) => self.library_frame(heap, symbols, top, unloaded),
                    None => {
                        heap.environment_mut(environment, |environment, _| environment.seal());
                        self.stacks.push(Value::Environment(environment));
                        self.finish(heap, 1)
                    }
                }
            }
            Job::Eval => self.eval_round(heap, symbols, top, base),
            Job::Load { environment_given } => {
                let environment_given = *environment_given;
                self.load_round(heap, symbols, top, base, environment_given)
            }
            Job::Text(text) => {
                let environment = text.environment;
                match text.next_form(heap, symbols, top)? {
                    None => {
                        let value = match text.delivered {
                            Delivered::Last => slots[Text::VALUE],
                            Delivered::Unspecified => Value::Unspecified,
                        };
                        self.stacks.push(value);
                        self.finish(heap, 1)
                    }
                    Some(TopLevelForm::Import(sets)) => {
                        let start = self.admit(Place::Above)?;
                        self.import_frame(environment, sets, start);
                        Ok(())
                    }
                    Some(TopLevelForm::Run(form)) => {
                        self.stacks.push(Value::Closure(form));
                        self.call(heap, symbols, 0, Place::Above)
                    }
                }
            }
            Job::Library(load) => {
                let environment = load.environment;
                match load.next_step(heap, symbols, top)? {
                    Step::Loaded => {
                        self.stacks.push(Value::Unspecified);
                        self.finish(heap, 1)
                    }
                    Step::Include {
                        source,
                        contents,
                        fold_case,
                    } => {
                        let start = self.admit(Place::Above)?;
                        let text =
                            Text::file(environment, source, contents, fold_case, Imports::Nowhere);
                        self.text_frame(text, start);
                        Ok(())
                    }
                    Step::Import(sets) => {
                        let start = self.admit(Place::Above)?;
                        self.import_frame(environment, sets, start);
                        Ok(())
                    }
                    Step::Run(form) => {
                        self.stacks.push(Value::Closure(form));
                        self.call(heap, symbols, 0, Place::Above)
                    }
                }
            }
        }
    }

    /// Starts the frame of `call`, whose `argc` arguments lie on top of the
    /// stack, as `start` admitted it. An `environment` frame gets a new open
    /// environment as its last slot. `site` is the call, when the frame
    /// takes the place of the frame that made it.
    pub(super) fn evaluation_frame(
        &mut self,
        heap: &mut Heap,
        call: EvaluationCall,
        argc: usize,
        site: Option<Site>,
        start: Start,
    ) {
        let job = match call {
            EvaluationCall::Environment => {
                let environment = heap.alloc_environment(Environment::open());
                self.stacks.push(Value::Environment(environment));
                Job::Environment {
                    sets: argc,
                    importing: Importing { at: 0, environment },
                }
            }
            EvaluationCall::Eval => Job::Eval,
            EvaluationCall::Load => Job::Load {
                environment_given: argc == 2,
            },
        };
        self.evaluating_frame(job, site, start);
    }

    /// Runs the round of the running frame, an `eval` frame whose slots, the
    /// datum and its environment, start at the stack index `base`: compiles
    /// the datum in the environment and calls the procedure that runs it in
    /// the frame's place, or, for an import declaration the environment
    /// takes, makes the frame an import frame of its sets and runs its round.
    fn eval_round(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        top: &mut TopLevel,
        base: usize,
    ) -> Result<(), Error> {
        let datum = self.stacks[base];
        let environment = environment_argument(self.stacks[base + 1])?;
        let mut imports = Imports::of(heap.environment(environment));
        let origin = Origin::Data;
        match top_level_form(heap, datum, origin, top, environment, symbols, &mut imports)? {
            TopLevelForm::Import(sets) => {
                self.stacks.cut_values(base);
                let job = self.push_import_slots(environment, sets);
                running_evaluation(&mut self.stacks).job = job;
                self.job_round(heap, symbols, top, base)
            }
            TopLevelForm::Run(form) => {
                self.stacks.push(Value::Closure(form));
                self.call(heap, symbols, 0, Place::InPlace)
            }
        }
    }

    /// Runs the first round of the running frame, a `load` frame whose
    /// slots, the file name and, when `environment_given`, an environment,
    /// start at the stack index `base`: asks for the file, makes the frame
    /// a text frame of it and runs its first round.
    fn load_round(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        top: &mut TopLevel,
        base: usize,
        environment_given: bool,
    ) -> Result<(), Error> {
        let filename = self.stacks[base];
        let Value::String(name) = filename else {
            return Err(Error::not_a_string(filename));
        };
        let environment = if environment_given {
            environment_argument(self.stacks[base + 1])?
        } else {
            top.interaction()
        };
        let name = heap.string(name).to_str().into_owned();
        let (source, contents) = top.find_file(&name, None).map_err(|reason| {
            Error::load_failed(filename, Value::String(heap.alloc_string(reason)))
        })?;
        let imports = Imports::of(heap.environment(environment));
        let text = Text::file(environment, source, contents, false, imports);
        self.stacks.cut_values(base);
        self.push_text_slots(&text);
        running_evaluation(&mut self.stacks).job = Job::Text(text);
        self.job_round(heap, symbols, top, base)
    }
}

/// Imports the import sets `sets` into the environment of `importing`, in
/// order from the set in progress on, which `importing` follows: for each
/// set, finds the library it names and binds each name the set yields.
/// Returns the library to load first when the set in progress names one
/// that is not loaded and that the resolver supplies, and `None` once
/// every set is imported.
fn import_sets(
    heap: &mut Heap,
    symbols: &mut SymbolTable,
    top: &mut TopLevel,
    sets: &[Value],
    importing: &mut Importing,
) -> Result<Option<Unloaded>, Error> {
    for (index, &set) in sets.iter().enumerate().skip(importing.at) {
        importing.at = index;
        let set = ImportSet::parse(heap, symbols, set)?;
        let library = match top.find_library(heap, symbols, &set.library)? {
            Found::Library(library) => library,
            Found::Source { source, text } => {
                return Ok(Some(Unloaded {
                    name: set.library,
                    source,
                    text,
                }));
            }
        };
        let exporter = library.environment();
        let imports = set.yielded(library, symbols)?;
        heap.environment_mut(importing.environment, |environment, _| {
            environment.import_all(exporter, imports)
        })
        .map_err(|conflict| match conflict {
            ImportConflict::ImportedTwice(name) => Error::identifier_imported_twice(name),
            ImportConflict::BoundBeforeImport(name) => Error::identifier_used_before_import(name),
        })?;
    }
    Ok(None)
}

impl Vm {
    /// Starts the frame that loads the library `unloaded` names from the
    /// source the resolver supplied for it, above the running frame once
    /// the ceiling admits it, and once its operator slot and its slot, a
    /// new open environment, are pushed. The text must hold one datum, a
    /// `define-library` of that name.
    fn library_frame(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        top: &TopLevel,
        unloaded: Unloaded,
    ) -> Result<(), Error> {
        let start = self.admit(Place::Above)?;
        let Unloaded { name, source, text } = unloaded;
        let source: Rc<str> = Rc::from(source);
        let not_it = || Error::library_source_does_not_define(name.datum());
        let mut reader = Reader::new(&text);
        let form = reader
            .read(heap, symbols)
            .map_err(|error| Error::read(error, &source))?
            .ok_or_else(not_it)?;
        let spans = Rc::new(reader.take_spans());
        if reader
            .read(heap, symbols)
            .map_err(|error| Error::read(error, &source))?
            .is_some()
        {
            return Err(not_it());
        }
        let (declared, declarations) = library_form(heap, symbols, form, &name)?;
        let environment = heap.alloc_environment(Environment::open());
        let mut load = LibraryLoad {
            name: declared,
            environment,
            loading: top.libraries.start_loading(&name),
            _form: heap.root(form),
            exports: Vec::new(),
            at: Location {
                source: Rc::clone(&source),
                span: spans.get(form),
            },
            cursors: Vec::new(),
        };
        load.cursors.push(Cursor {
            kind: Items::Declarations,
            items: declarations,
            spans,
            reading: Reading::root(source),
            _keeps: None,
        });
        self.push_operator_slot();
        self.stacks.push(Value::Environment(environment));
        self.evaluating_frame(Job::Library(load), None, start);
        Ok(())
    }
}

impl LibraryLoad {
    /// Processes the library's items in order up to one that runs code, a
    /// body form, a file of body forms or an import declaration, and
    /// returns it, or completes the library when no item is left. R7RS
    /// §5.6.1: "The begin, include, and include-ci declarations are used to
    /// specify the body of the library", and the library's own forms are
    /// evaluated in order.
    fn next_step(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        top: &mut TopLevel,
    ) -> Result<Step, Error> {
        loop {
            let Some(cursor) = self.cursors.last_mut() else {
                self.complete(heap, top)?;
                return Ok(Step::Loaded);
            };
            let Some(item) = cursor.items.next() else {
                self.cursors.pop();
                continue;
            };
            let (kind, spans, reading) = (
                cursor.kind,
                Rc::clone(&cursor.spans),
                cursor.reading.clone(),
            );
            let source = Rc::clone(reading.name());
            self.at = Location {
                source: Rc::clone(&source),
                span: spans.get(item),
            };
            let origin = Origin::Text {
                spans: &spans,
                source: &source,
            };
            match kind {
                Items::Files(included) => {
                    let Value::String(filename) = item else {
                        unreachable!("a filename cursor holds strings");
                    };
                    let (resolved, text) = top.find_include(heap, filename, Some(&reading))?;
                    match included {
                        Included::Body { fold_case } => {
                            return Ok(Step::Include {
                                source: resolved,
                                contents: text,
                                fold_case,
                            });
                        }
                        Included::Declarations => {
                            self.push_declarations(heap, symbols, &reading, resolved, &text)?;
                        }
                    }
                }
                Items::Body => {
                    let form = compile(heap, item, origin, top, self.environment, symbols)?;
                    return Ok(Step::Run(form));
                }
                Items::Declarations => {
                    if let Some(sets) = import_declaration(heap, item, origin, top)? {
                        return Ok(Step::Import(sets));
                    }
                    let malformed = || Error::malformed_define_library(item);
                    let mut parts = elements(heap, item).map_err(|_| malformed())?.into_iter();
                    let cursor = |kind, items| Cursor {
                        kind,
                        items,
                        spans: Rc::clone(&spans),
                        reading: reading.clone(),
                        _keeps: None,
                    };
                    let included = match parts.next() {
                        Some(Value::Symbol(Symbol::EXPORT)) => {
                            for spec in parts {
                                let (internal, external) =
                                    export_spec(heap, spec).ok_or_else(malformed)?;
                                self.exports.push(Exported {
                                    internal,
                                    external,
                                    at: self.at.clone(),
                                });
                            }
                            continue;
                        }
                        Some(Value::Symbol(Symbol::BEGIN)) => {
                            self.cursors.push(cursor(Items::Body, parts));
                            continue;
                        }
                        Some(Value::Symbol(Symbol::COND_EXPAND)) => {
                            let Value::Pair(pair) = item else {
                                unreachable!("a declaration with a head is a pair");
                            };
                            let clauses = heap.cdr(pair);
                            let selected =
                                select_declarations(heap, symbols, &mut top.libraries, clauses)
                                    .map_err(|refusal| match refusal {
                                        CondExpandRefusal::Malformed => malformed(),
                                        CondExpandRefusal::NoClause => {
                                            Error::no_cond_expand_clause(item)
                                        }
                                    })?;
                            let declarations = elements(heap, selected).map_err(|_| malformed())?;
                            self.cursors
                                .push(cursor(Items::Declarations, declarations.into_iter()));
                            continue;
                        }
                        Some(Value::Symbol(Symbol::INCLUDE)) => Included::Body { fold_case: false },
                        Some(Value::Symbol(Symbol::INCLUDE_CI)) => {
                            Included::Body { fold_case: true }
                        }
                        Some(Value::Symbol(Symbol::INCLUDE_LIBRARY_DECLARATIONS)) => {
                            Included::Declarations
                        }
                        _ => return Err(malformed()),
                    };
                    let filenames = filenames(parts).ok_or_else(malformed)?;
                    let filenames: Vec<Value> = filenames.into_iter().map(Value::String).collect();
                    self.cursors
                        .push(cursor(Items::Files(included), filenames.into_iter()));
                }
            }
        }
    }

    /// Reads every datum of `text`, the text of the file `source`, which an
    /// `include-library-declarations` declaration includes from the file
    /// `reading`, and makes each a list of one declaration to process next,
    /// the first datum first.
    fn push_declarations(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        reading: &Reading,
        source: String,
        text: &str,
    ) -> Result<(), Error> {
        let source: Rc<str> = Rc::from(source);
        let data = read_data(heap, symbols, &source, text, false)?;
        let inside = reading.enter(source);
        for (datum, spans) in data.into_iter().rev() {
            self.cursors.push(Cursor {
                kind: Items::Declarations,
                items: vec![datum].into_iter(),
                spans: Rc::new(spans),
                reading: inside.clone(),
                _keeps: Some(heap.root(datum)),
            });
        }
        Ok(())
    }

    /// Completes the library once no item is left: reads the binding each
    /// export spec names, seals the environment and enters the library
    /// among the loaded ones. R7RS §5.6.1 on `export`: "An export spec
    /// takes one of the following forms: ⟨identifier⟩, (rename
    /// ⟨identifier1⟩ ⟨identifier2⟩)", and in the second form "the
    /// identifier1 is exported under the name identifier2". An identifier
    /// the library neither defines nor imports is `exported identifier not
    /// defined`, and a name exported with two different bindings
    /// `identifier exported twice`.
    fn complete(&mut self, heap: &mut Heap, top: &mut TopLevel) -> Result<(), Error> {
        let environment = self.environment;
        let mut exports = FxHashMap::default();
        for exported in &self.exports {
            let found = heap
                .environment(environment)
                .export(exported.internal, heap.locations());
            let refusal = match found {
                None => Error::exported_identifier_not_defined(exported.internal, self.name),
                Some(export) => match exports.entry(exported.external) {
                    hash_map::Entry::Vacant(entry) => {
                        entry.insert(export);
                        continue;
                    }
                    hash_map::Entry::Occupied(entry) if *entry.get() == export => continue,
                    hash_map::Entry::Occupied(_) => {
                        Error::identifier_exported_twice(exported.external)
                    }
                },
            };
            self.at = exported.at.clone();
            return Err(refusal);
        }
        heap.environment_mut(environment, |environment, _| environment.seal());
        let library = Library::new(exports, environment, heap);
        top.libraries.register(&self.loading, library);
        Ok(())
    }
}

/// The activation of the running frame, an evaluation frame.
fn running_evaluation(stacks: &mut Stacks) -> &mut Evaluating {
    running_evaluation_and_values(stacks).0
}

/// The activation of the running frame, an evaluation frame, with the
/// values.
fn running_evaluation_and_values(stacks: &mut Stacks) -> (&mut Evaluating, &[Value]) {
    let (Some(Protocol::Evaluating(evaluating)), values) = stacks.running_protocol_and_values()
    else {
        unreachable!("an evaluation round runs in an evaluation frame");
    };
    (evaluating, values)
}

/// The environment `value`, an argument of `eval` or `load`, is; a value
/// that is no environment is `not an environment`.
fn environment_argument(value: Value) -> Result<EnvironmentHandle, Error> {
    match value {
        Value::Environment(environment) => Ok(environment),
        other => Err(Error::not_an_environment(other)),
    }
}

/// The name, as it is written, and the declarations of `form`, the datum
/// of the source of the library `name`. A datum that is no `define-library`
/// of `name` is `library source does not define it`, and a `define-library`
/// whose name or declarations are not well formed is `malformed
/// define-library`.
fn library_form(
    heap: &Heap,
    symbols: &SymbolTable,
    form: Value,
    name: &LibraryName,
) -> Result<(Value, vec::IntoIter<Value>), Error> {
    let not_it = || Error::library_source_does_not_define(name.datum());
    let Value::Pair(pair) = form else {
        return Err(not_it());
    };
    let Value::Symbol(Symbol::DEFINE_LIBRARY) = heap.car(pair) else {
        return Err(not_it());
    };
    let malformed = || Error::malformed_define_library(form);
    let mut parts = elements(heap, form).map_err(|_| malformed())?.into_iter();
    parts.next();
    let declared = parts.next().ok_or_else(malformed)?;
    let parsed = LibraryName::parse(heap, symbols, declared).ok_or_else(malformed)?;
    if parsed != *name {
        return Err(not_it());
    }
    Ok((declared, parts))
}

/// The binding an export spec exports, by the identifier that names it in
/// the library, and the name it exports it under; `None` when `spec` is no
/// export spec.
fn export_spec(heap: &Heap, spec: Value) -> Option<(Symbol, Symbol)> {
    if let Value::Symbol(name) = spec {
        return Some((name, name));
    }
    match elements(heap, spec).ok()?.as_slice() {
        &[
            Value::Symbol(Symbol::RENAME),
            Value::Symbol(internal),
            Value::Symbol(external),
        ] => Some((internal, external)),
        _ => None,
    }
}

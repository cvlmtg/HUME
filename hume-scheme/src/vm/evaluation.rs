//! Evaluation frames: how the VM imports, so that the work reaches the
//! interpreter's top-level state from a round of a frame on the VM's
//! stacks, never from a run of its own.
//!
//! An evaluation frame's slots are its job's values, laid out as the job
//! says. The activation holds the job, with what the job keeps in Rust
//! state, and how many slots the frame owns. A collection does not trace
//! that state, so a heap value the job keeps there is a part of a value
//! the job roots. A round first cuts the stack back to those slots, so
//! whatever an awaited call delivered is dropped and the frame awaits any
//! number of values.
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
//! A call of `environment` starts the same frame over its arguments, with
//! a new environment as its last slot, which it seals and delivers instead.
//! A call of `eval` starts a frame whose slots are the datum and the
//! environment. Its one round compiles the datum there and calls the
//! procedure that runs it in the frame's place, so the datum's values are
//! the call's. In the interaction environment a datum that is an import
//! declaration makes the frame an import frame instead.
//!
//! A call of `load` starts a frame whose slots are the file name and the
//! environment. Its first round asks the include resolver for the file,
//! and the frame becomes a text frame: its one slot is the environment, and
//! it keeps the file's name and text and where its reader stopped. Each
//! round reads the next datum, compiles it, and calls the procedure that
//! runs it above the frame, so each form is compiled after the one before
//! it has run. In the interaction environment a datum that is an import
//! declaration starts an import frame above it instead. A frame that has
//! read the whole text delivers the unspecified value.
//!
//! A frame a call started in the place of the calling frame keeps the call
//! it replaced, which a backtrace shows for a frame with no source of its
//! own.

use std::collections::hash_map;
use std::rc::Rc;
use std::vec;

use rustc_hash::FxHashMap;

use super::room::{Place, Start};
use super::{Activation, Frame, Site, Vm};
use crate::compiler::{
    Environment, Imports, Origin, TopLevelForm, compile, select_declarations, top_level_form,
};
use crate::error::{Error, Halt, Location};
use crate::heap::{EnvironmentHandle, Heap, Rooted, Variable};
use crate::library::{Found, ImportSet, Library, LibraryName, Loading, import_declaration};
use crate::lists::elements;
use crate::reader::{Reader, SpanTable, Suspended};
use crate::symbol::{Symbol, SymbolTable};
use crate::toplevel::TopLevel;
use crate::value::Value;

/// An evaluation frame's activation.
pub(super) struct Evaluating {
    job: Job,
    /// How many slots the frame owns.
    slots: usize,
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

/// What an evaluation frame does.
pub(super) enum Job {
    /// An import declaration: where each of its sets is, and the index of
    /// the set in progress.
    Import { sets: Box<[Location]>, at: usize },
    /// A call of `environment`: the index of the import set in progress.
    Environment { at: usize },
    /// A call of `eval`.
    Eval,
    /// A call of `load`, before it has the file.
    Load,
    /// A `load` that has the file: the forms it has still to read.
    Text(Text),
    /// A library loading from its source.
    Library(LibraryLoad),
}

/// A library loading from its source, R7RS §5.6.1: "(define-library
/// ⟨library name⟩ ⟨library declaration⟩ ...)".
pub(super) struct LibraryLoad {
    /// The library's name as the form writes it, a part of the form.
    name: Value,
    /// Keeps the library among those being loaded while the frame lives.
    loading: Loading,
    /// Keeps the `define-library` form alive, which `name` and the items of
    /// every cursor are parts of.
    _form: Rooted,
    /// What each export spec read so far exports, in order.
    exports: Vec<Exported>,
    /// What is left of each list of items being processed, innermost last.
    cursors: Vec<Cursor>,
    /// How many of `cursors` each source they were read from has, so an
    /// include of an open file is refused in constant time.
    open: FxHashMap<Rc<str>, usize>,
    /// Where the item in progress is.
    at: Location,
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
    source: Rc<str>,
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

/// The file a `load` or a library's `include` evaluates and how far it has
/// read.
pub(super) struct Text {
    /// The name the include resolver gave the file.
    source: Rc<str>,
    contents: Rc<str>,
    /// Where the reader stopped after the last form.
    suspended: Suspended,
    /// Where the file's import declarations may be.
    imports: Imports,
}

impl Text {
    /// The text `contents` of the file `source`, to be read from its start,
    /// as if it began with `#!fold-case` when `fold_case` is set, whose
    /// import declarations may be where `imports` says.
    fn new(source: String, contents: String, fold_case: bool, imports: Imports) -> Self {
        let contents: Rc<str> = Rc::from(contents);
        let reader = Reader::new(&contents);
        let suspended = if fold_case {
            reader.fold_case()
        } else {
            reader
        }
        .suspend();
        Self {
            source: Rc::from(source),
            contents,
            suspended,
            imports,
        }
    }
}

impl LibraryLoad {
    /// Processes the items of `cursor` before what is left of the others.
    fn push(&mut self, cursor: Cursor) {
        *self.open.entry(Rc::clone(&cursor.source)).or_insert(0) += 1;
        self.cursors.push(cursor);
    }

    /// Drops the innermost list, which has no item left.
    fn pop(&mut self) {
        let cursor = self.cursors.pop().expect("a list is being processed");
        let hash_map::Entry::Occupied(mut open) = self.open.entry(cursor.source) else {
            unreachable!("a cursor's source is counted while it is open");
        };
        *open.get_mut() -= 1;
        if *open.get() == 0 {
            open.remove();
        }
    }

    /// Whether `source` is the source of a list being processed.
    fn is_open(&self, source: &str) -> bool {
        self.open.contains_key(source)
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
            Job::Import { sets, at } => Some(sets[*at].clone()),
            Job::Library(load) => Some(load.at.clone()),
            Job::Environment { .. } | Job::Eval | Job::Load | Job::Text(_) => None,
        }
    }
}

impl Vm {
    /// Imports the import sets `sets`, each with where it is, into
    /// `environment`: a run whose outermost frame is an import frame.
    pub(crate) fn run_import(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        top: &mut TopLevel,
        environment: EnvironmentHandle,
        sets: Vec<(Value, Location)>,
    ) -> Result<Value, Halt> {
        let started = self
            .admit(Place::Above)
            .map(|start| self.import_frame(environment, sets, start));
        self.complete(heap, symbols, top, started)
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
        let (job, slots) = self.push_import_slots(environment, sets);
        self.evaluating_frame(job, slots, None, start);
    }

    /// Pushes the slots of an import frame, the import sets `sets` then
    /// `environment`, and returns its job and how many slots it owns.
    fn push_import_slots(
        &mut self,
        environment: EnvironmentHandle,
        sets: Vec<(Value, Location)>,
    ) -> (Job, usize) {
        let slots = sets.len() + 1;
        let (values, locations): (Vec<Value>, Vec<Location>) = sets.into_iter().unzip();
        let values = values.into_iter().chain([Value::Environment(environment)]);
        self.stack.extend(values.map(Variable::Value));
        let job = Job::Import {
            sets: locations.into_boxed_slice(),
            at: 0,
        };
        (job, slots)
    }

    /// Pushes the operator slot of a frame no call made, which the frame's
    /// value takes.
    fn push_operator_slot(&mut self) {
        self.stack.push(Variable::Value(Value::Unspecified));
    }

    /// Starts the evaluation frame of `job`, whose `slots` are on top of the
    /// stack, as `start` admitted it. `site` is the call, when the frame
    /// takes the place of the frame that made it.
    fn evaluating_frame(&mut self, job: Job, slots: usize, site: Option<Site>, start: Start) {
        let frame = Frame {
            base: self.stack.len() - slots,
            activation: Activation::Evaluating(Box::new(Evaluating {
                job,
                slots,
                site,
                raised: Vec::new(),
            })),
        };
        self.start(frame, start);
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
        let evaluating = running_evaluation(&mut self.frames);
        let slots = evaluating.slots;
        self.stack.truncate(base + slots);
        let ran = match evaluating.job {
            Job::Import { at, .. } | Job::Environment { at } => {
                self.import_round(heap, symbols, top, base, slots, at)
            }
            Job::Eval => self.eval_round(heap, symbols, top, base),
            Job::Load => self.load_round(heap, symbols, top, base, slots),
            Job::Text(_) => self.text_round(heap, symbols, top, base),
            Job::Library(_) => self.library_round(heap, symbols, top, base),
        };
        ran.map_err(|mut error| {
            let raised = error.take_backtrace();
            if !raised.is_empty() {
                // A round reads and compiles before it starts a frame, so
                // the frame that erred is the running one.
                running_evaluation(&mut self.frames).raised = raised;
            }
            error
        })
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
        let (job, slots) = match call {
            EvaluationCall::Environment => {
                let environment = heap.alloc_environment(Environment::open());
                self.stack
                    .push(Variable::Value(Value::Environment(environment)));
                (Job::Environment { at: 0 }, argc + 1)
            }
            EvaluationCall::Eval => (Job::Eval, argc),
            EvaluationCall::Load => (Job::Load, argc),
        };
        self.evaluating_frame(job, slots, site, start);
    }

    /// Runs the round of the running frame, an import frame whose `slots`
    /// start at the stack index `base`, from its set `first` on.
    fn import_round(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        top: &mut TopLevel,
        base: usize,
        slots: usize,
        first: usize,
    ) -> Result<(), Error> {
        let sets = slots - 1;
        let Value::Environment(environment) = self.stack[base + sets].get(heap) else {
            unreachable!("an import frame's last slot is its environment");
        };
        for index in first..sets {
            match &mut running_evaluation(&mut self.frames).job {
                Job::Import { at, .. } | Job::Environment { at } => *at = index,
                Job::Eval | Job::Load | Job::Text(_) | Job::Library(_) => {
                    unreachable!("an import round runs in an import frame")
                }
            }
            let set = ImportSet::parse(heap, symbols, self.stack[base + index].get(heap))?;
            let library = match top.find_library(heap, symbols, &set.library)? {
                Found::Library(library) => library,
                Found::Source { source, text } => {
                    return self.library_frame(heap, symbols, top, &set.library, source, &text);
                }
            };
            let imports = set.yielded(library, symbols)?;
            heap.environment_mut(environment, |environment, _| {
                environment.import_all(imports)
            })
            .map_err(Error::identifier_imported_twice)?;
        }
        let delivered = if matches!(
            running_evaluation(&mut self.frames).job,
            Job::Environment { .. }
        ) {
            heap.environment_mut(environment, |environment, _| environment.seal());
            Value::Environment(environment)
        } else {
            Value::Unspecified
        };
        self.stack.push(Variable::Value(delivered));
        self.finish(heap, 1)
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
        let datum = self.stack[base].get(heap);
        let environment = environment_argument(self.stack[base + 1].get(heap))?;
        let mut imports = Imports::of(heap.environment(environment));
        let origin = Origin::Data;
        match top_level_form(heap, datum, origin, top, environment, symbols, &mut imports)? {
            TopLevelForm::Import(sets) => {
                self.stack.truncate(base);
                let (job, slots) = self.push_import_slots(environment, sets);
                let evaluating = running_evaluation(&mut self.frames);
                evaluating.job = job;
                evaluating.slots = slots;
                self.import_round(heap, symbols, top, base, slots, 0)
            }
            TopLevelForm::Run(form) => {
                self.stack.push(Variable::Value(Value::Closure(form)));
                self.tail_apply(heap, symbols, 0)
            }
        }
    }
}

impl Vm {
    /// Runs the first round of the running frame, a `load` frame whose
    /// `slots`, the file name and perhaps an environment, start at the stack
    /// index `base`: asks for the file, makes the frame a text frame whose
    /// one slot is the environment, and runs its first round.
    fn load_round(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        top: &mut TopLevel,
        base: usize,
        slots: usize,
    ) -> Result<(), Error> {
        let filename = self.stack[base].get(heap);
        let Value::String(name) = filename else {
            return Err(Error::not_a_string(filename));
        };
        let environment = if slots == 2 {
            environment_argument(self.stack[base + 1].get(heap))?
        } else {
            top.interaction()
        };
        let name = heap.string(name).to_str().into_owned();
        let (source, contents) = top.find_file(&name, None).map_err(|reason| {
            Error::load_failed(filename, Value::String(heap.alloc_string(reason)))
        })?;
        self.stack.truncate(base);
        self.stack
            .push(Variable::Value(Value::Environment(environment)));
        let imports = Imports::of(heap.environment(environment));
        let evaluating = running_evaluation(&mut self.frames);
        evaluating.slots = 1;
        evaluating.job = Job::Text(Text::new(source, contents, false, imports));
        self.text_round(heap, symbols, top, base)
    }

    /// Runs a round of the running frame, a text frame whose one slot, the
    /// environment, is at the stack index `base`: reads the next datum of
    /// the file and calls the procedure that runs it, or starts the import
    /// frame of an import declaration the text may have, or delivers the
    /// unspecified value when the file has none.
    fn text_round(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        top: &mut TopLevel,
        base: usize,
    ) -> Result<(), Error> {
        let Value::Environment(environment) = self.stack[base].get(heap) else {
            unreachable!("a text frame's slot is its environment");
        };
        let Job::Text(text) = &mut running_evaluation(&mut self.frames).job else {
            unreachable!("a text round runs in a text frame");
        };
        let mut reader = Reader::resume(&text.contents, text.suspended);
        let Some(datum) = reader
            .read(heap, symbols)
            .map_err(|error| Error::read(error, &text.source))?
        else {
            text.imports.finish(&text.source)?;
            self.stack.push(Variable::Value(Value::Unspecified));
            return self.finish(heap, 1);
        };
        let origin = Origin::Text {
            spans: reader.spans(),
            source: &text.source,
        };
        let imports = &mut text.imports;
        let form = top_level_form(heap, datum, origin, top, environment, symbols, imports)?;
        text.suspended = reader.suspend();
        match form {
            TopLevelForm::Import(sets) => {
                let start = self.admit(Place::Above)?;
                self.import_frame(environment, sets, start);
                Ok(())
            }
            TopLevelForm::Run(form) => {
                self.stack.push(Variable::Value(Value::Closure(form)));
                self.apply(heap, symbols, 0)
            }
        }
    }
}

impl Vm {
    /// Starts the frame that loads the library `name` from `text`, the text
    /// of the source `source` the resolver supplied for it, above the
    /// running frame once the ceiling admits it, and once its operator slot
    /// and its slot, a new open environment, are pushed. The text must hold
    /// one datum, a `define-library` of `name`.
    fn library_frame(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        top: &TopLevel,
        name: &LibraryName,
        source: String,
        text: &str,
    ) -> Result<(), Error> {
        let start = self.admit(Place::Above)?;
        let source: Rc<str> = Rc::from(source);
        let not_it = || Error::library_source_does_not_define(name.datum());
        let mut reader = Reader::new(text);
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
        let (declared, declarations) = library_form(heap, symbols, form, name)?;
        let environment = heap.alloc_environment(Environment::open());
        let mut load = LibraryLoad {
            name: declared,
            loading: top.libraries.start_loading(name),
            _form: heap.root(form),
            exports: Vec::new(),
            at: Location {
                source: Rc::clone(&source),
                span: spans.get(form),
            },
            cursors: Vec::new(),
            open: FxHashMap::default(),
        };
        load.push(Cursor {
            kind: Items::Declarations,
            items: declarations,
            spans,
            source,
            _keeps: None,
        });
        self.environment_frame(Job::Library(load), environment, start);
        Ok(())
    }

    /// Starts the frame of `job`, a job whose one slot is `environment`, as
    /// `start` admitted it, once its operator slot and its slot are pushed.
    fn environment_frame(&mut self, job: Job, environment: EnvironmentHandle, start: Start) {
        self.push_operator_slot();
        self.stack
            .push(Variable::Value(Value::Environment(environment)));
        self.evaluating_frame(job, 1, None, start);
    }

    /// Runs a round of the running frame, a library frame whose one slot,
    /// the library's environment, is at the stack index `base`: processes
    /// the library's items in order up to one that runs code, a body form,
    /// a file of body forms or an import declaration, and starts it, or
    /// completes the library when no item is left. R7RS §5.6.1: "The begin,
    /// include, and include-ci declarations are used to specify the body of
    /// the library", and the library's own forms are evaluated in order.
    fn library_round(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        top: &mut TopLevel,
        base: usize,
    ) -> Result<(), Error> {
        let Value::Environment(environment) = self.stack[base].get(heap) else {
            unreachable!("a library frame's slot is its environment");
        };
        loop {
            let load = running_library_load(&mut self.frames);
            let Some(cursor) = load.cursors.last_mut() else {
                return self.complete_library(heap, top, environment);
            };
            let Some(item) = cursor.items.next() else {
                load.pop();
                continue;
            };
            let (kind, spans, source) = (
                cursor.kind,
                Rc::clone(&cursor.spans),
                Rc::clone(&cursor.source),
            );
            load.at = Location {
                source: Rc::clone(&source),
                span: spans.get(item),
            };
            let origin = Origin::Text {
                spans: &spans,
                source: &source,
            };
            match kind {
                Items::Files(included) => {
                    let (resolved, text) = self.find_include(heap, top, item, &source)?;
                    match included {
                        Included::Body { fold_case } => {
                            let start = self.admit(Place::Above)?;
                            let text = Text::new(resolved, text, fold_case, Imports::Nowhere);
                            self.environment_frame(Job::Text(text), environment, start);
                            return Ok(());
                        }
                        Included::Declarations => {
                            self.push_declarations(heap, symbols, resolved, &text)?;
                        }
                    }
                }
                Items::Body => {
                    let form = compile(heap, item, origin, top, environment, symbols)?;
                    self.stack.push(Variable::Value(Value::Closure(form)));
                    return self.apply(heap, symbols, 0);
                }
                Items::Declarations => {
                    if let Some(sets) = import_declaration(heap, item, origin, top)? {
                        let start = self.admit(Place::Above)?;
                        self.import_frame(environment, sets, start);
                        return Ok(());
                    }
                    let malformed = || Error::malformed_define_library(item);
                    let mut parts = elements(heap, item).map_err(|_| malformed())?.into_iter();
                    let cursor = |kind, items| Cursor {
                        kind,
                        items,
                        spans: Rc::clone(&spans),
                        source: Rc::clone(&source),
                        _keeps: None,
                    };
                    let included = match parts.next() {
                        Some(Value::Symbol(Symbol::EXPORT)) => {
                            for spec in parts {
                                let (internal, external) =
                                    export_spec(heap, spec).ok_or_else(malformed)?;
                                load.exports.push(Exported {
                                    internal,
                                    external,
                                    at: load.at.clone(),
                                });
                            }
                            continue;
                        }
                        Some(Value::Symbol(Symbol::BEGIN)) => {
                            load.push(cursor(Items::Body, parts));
                            continue;
                        }
                        Some(Value::Symbol(Symbol::COND_EXPAND)) => {
                            let Value::Pair(pair) = item else {
                                unreachable!("a declaration with a head is a pair");
                            };
                            let clauses = heap.cdr(pair);
                            let selected = select_declarations(heap, symbols, top, origin, clauses)
                                .ok_or_else(malformed)?
                                .ok_or_else(|| Error::no_cond_expand_clause(item))?;
                            let declarations = elements(heap, selected).map_err(|_| malformed())?;
                            load.push(cursor(Items::Declarations, declarations.into_iter()));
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
                    let filenames: Vec<Value> = parts.collect();
                    let strings = filenames
                        .iter()
                        .all(|filename| matches!(filename, Value::String(_)));
                    if filenames.is_empty() || !strings {
                        return Err(malformed());
                    }
                    load.push(cursor(Items::Files(included), filenames.into_iter()));
                }
            }
        }
    }

    /// The name the include resolver gives the file `filename`, a string of
    /// an include declaration of the running frame, a library frame, that
    /// is in the source `including`, with its text. A file the resolver does
    /// not supply, or that is the source of a list the frame is processing,
    /// is `cannot include`.
    fn find_include(
        &mut self,
        heap: &mut Heap,
        top: &TopLevel,
        filename: Value,
        including: &str,
    ) -> Result<(String, String), Error> {
        let Value::String(filename) = filename else {
            unreachable!("a filename cursor holds strings");
        };
        let load = running_library_load(&mut self.frames);
        top.find_include(heap, filename, Some(including), |resolved| {
            load.is_open(resolved)
        })
    }

    /// Reads every datum of `text`, the text of the file `source`, which an
    /// `include-library-declarations` declaration of the running frame, a
    /// library frame, includes, and makes each a list of one declaration for
    /// the frame to process next, the first datum first.
    fn push_declarations(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        source: String,
        text: &str,
    ) -> Result<(), Error> {
        let source: Rc<str> = Rc::from(source);
        let mut reader = Reader::new(text);
        let mut cursors = Vec::new();
        while let Some(datum) = reader
            .read(heap, symbols)
            .map_err(|error| Error::read(error, &source))?
        {
            cursors.push(Cursor {
                kind: Items::Declarations,
                items: vec![datum].into_iter(),
                spans: Rc::new(reader.take_spans()),
                source: Rc::clone(&source),
                _keeps: Some(heap.root(datum)),
            });
        }
        let load = running_library_load(&mut self.frames);
        for cursor in cursors.into_iter().rev() {
            load.push(cursor);
        }
        Ok(())
    }

    /// Completes the running frame, a library frame with no item left whose
    /// library's environment is `environment`: reads the binding each export
    /// spec names, seals the environment, enters the library among the
    /// loaded ones and delivers the unspecified value. R7RS §5.6.1 on
    /// `export`: "An export spec takes one of the following forms:
    /// ⟨identifier⟩, (rename ⟨identifier1⟩ ⟨identifier2⟩)", and in the
    /// second form "the identifier1 is exported under the name
    /// identifier2". An identifier the library neither defines nor imports
    /// is `exported identifier not defined`, and a name exported with two
    /// different bindings `identifier exported twice`.
    fn complete_library(
        &mut self,
        heap: &mut Heap,
        top: &mut TopLevel,
        environment: EnvironmentHandle,
    ) -> Result<(), Error> {
        let load = running_library_load(&mut self.frames);
        let mut exports = FxHashMap::default();
        for exported in &load.exports {
            let found = heap
                .environment(environment)
                .export(exported.internal, heap.locations());
            let refusal = match found {
                None => Error::exported_identifier_not_defined(exported.internal, load.name),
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
            load.at = exported.at.clone();
            return Err(refusal);
        }
        heap.environment_mut(environment, |environment, _| environment.seal());
        let library = Library::from_source(exports, heap.root(Value::Environment(environment)));
        top.libraries.register(&load.loading, library);
        self.stack.push(Variable::Value(Value::Unspecified));
        self.finish(heap, 1)
    }
}

/// The activation of the running frame, an evaluation frame.
fn running_evaluation(frames: &mut [Frame]) -> &mut Evaluating {
    let Some(Frame {
        activation: Activation::Evaluating(evaluating),
        ..
    }) = frames.last_mut()
    else {
        unreachable!("an evaluation round runs in an evaluation frame");
    };
    evaluating
}

/// The load the running frame, a library frame, does.
fn running_library_load(frames: &mut [Frame]) -> &mut LibraryLoad {
    let Job::Library(load) = &mut running_evaluation(frames).job else {
        unreachable!("a library round runs in a library frame");
    };
    load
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

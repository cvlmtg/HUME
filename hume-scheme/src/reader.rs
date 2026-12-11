//! The reader: turns source text into data, one datum per [`Reader::read`].
//!
//! Input nested to any depth reads in constant Rust stack. The stacks a
//! read keeps its open constructs on are empty between reads and keep their
//! capacity, so a source of many datums does not reallocate them per datum.
//! Allocation never collects, so the values a read holds need no rooting
//! while it runs.
//!
//! R7RS §7.1.1 reserves `[ ] { }` "for future extensions to the language".
//! `[` and `]` read as `(` and `)` and are delimiters, as R6RS §4.2 has
//! them, since HUME's runtime and plugins write `(let ([x 1]) x)`. A list
//! closes with the kind of bracket that opened it, and a closing bracket of
//! the other kind is `MismatchedClose`, also in a vector or bytevector,
//! which open with a parenthesis only. `{` and `}` stay reserved, as in
//! R6RS, and are not delimiters.
//!
//! Inside `#u8(`, a token other than a closing bracket, a datum comment or
//! number syntax is a `NotAByte` error at its start, and a datum there must
//! be an integer from 0 to 255. A datum after a list's dotted tail fails
//! where it starts, before any of it is read.
//!
//! The directives `#!fold-case` and `#!no-fold-case` are intertoken space
//! that sets the reader's fold state, which starts off and holds across
//! reads. While it is on, every identifier not enclosed in vertical lines is
//! folded before it is interned, and so is a `#\` token longer than one
//! character before its name or hex digits are resolved. One-character `#\`
//! tokens, `|...|` identifiers, strings and numbers are never folded. Any
//! other `#!` is `UnknownDirective`.
//!
//! A reader reads a text that is all there, or a [`Source`] that supplies
//! more when the text runs out, and reads both alike: it takes the end of
//! the text as the end of the input only once the source says it ended.
//! Each byte is scanned a bounded number of times whatever sizes the source
//! delivers. Nothing a reader keeps between two tokens borrows the text,
//! which a source may move when it grows.
//!
//! The tokens R7RS §7.1.1 requires to end at a delimiter (identifiers,
//! numbers, booleans, characters, directives and `.`) all end at the next
//! delimiter. An atom is a lone `.`, number syntax, or an identifier, tested
//! in that order. Number syntax that names no supported number is a number
//! error, never an identifier: `1+` fails to parse rather than reading as a
//! symbol.
//!
//! A read error carries a byte offset into the source
//! ([`ReadError::offset`]). The first error stops the reader, and every later
//! read returns it, because no position to continue from is defined.
//!
//! [`Reader::read`] returns the datum with a [`SpanTable`] of the source
//! range of each object the read allocated, which is empty when the reader
//! records no spans. A span is a half-open byte range of the source. A
//! list's first pair covers the whole list, and a later pair covers from its
//! element's datum to the closing bracket. An abbreviation's outer pair
//! covers the prefix and the datum, and its inner pair covers the datum. A
//! datum's span includes its abbreviation or label prefix, while a labelled
//! object's own span starts after its `#n=`.
//!
//! A datum label's scope is the outermost datum it appears in. A datum
//! comment's datum sees the labels opened before it, and the labels it opens
//! end with it. A reference `#n#` reads as its label's object, also while
//! the label's datum is still open: defining the label writes the object
//! into the slot of each such reference, one write per reference, so the
//! cost does not grow with the size of the datum. A label whose datum is a
//! reference to another open label becomes another name for that label.

mod repertoire;
mod spans;

pub use spans::SpanTable;

use std::borrow::Cow;
use std::collections::hash_map;
use std::fmt;
use std::mem;
use std::ops::Range;
use std::rc::Rc;

use rustc_hash::FxHashMap;

use crate::case::fold_text;
use crate::heap::{BytevectorHandle, Heap, HeapRef, PairHandle, VectorHandle, Writable};
use crate::number_text::{self, Radix};
use crate::symbol::Symbol;
use crate::value::Value;
use repertoire::Role;

/// Malformed input: what is wrong and where.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadError {
    pub kind: ReadErrorKind,
    /// A byte offset into the source: the opening of the innermost construct
    /// still open at end of input, or else the start of the offending token
    /// or escape.
    pub offset: usize,
}

/// The ways input can be malformed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadErrorKind {
    /// A closing bracket with nothing open.
    UnexpectedClose(Bracket),
    /// A closing bracket of the other kind than the one that opened the
    /// innermost list, vector or bytevector.
    MismatchedClose(Bracket),
    /// A `.` that does not follow an element of a list without a dot.
    UnexpectedDot,
    /// A datum after a list's dotted tail.
    DatumAfterTail,
    /// A prefix (`'`, `` ` ``, `,`, `,@`, `#;`, `#n=`) or a dot with no datum
    /// after it.
    MissingDatum,
    /// A construct still open at end of input.
    Unterminated(Construct),
    /// A token starting with `{` or `}`.
    ReservedCharacter,
    /// A `#` followed by nothing the reader knows, or `#\` at end of input.
    UnknownHashSyntax,
    /// An atom that is neither number syntax nor an identifier.
    InvalidIdentifier,
    /// Number syntax that names no supported number.
    InvalidNumber,
    /// An exact integer with no `i64` value, or an exact ratio with a part
    /// past `u64`, an implementation restriction.
    UnrepresentableExact,
    /// A backslash escape that is not one the delimiter allows.
    UnknownEscape,
    /// A `\x` escape with no digits, a non-hex digit or no closing `;`.
    MalformedHexEscape,
    /// A hex value that is a surrogate or past U+10FFFF.
    NotAScalarValue,
    /// A `#\` token longer than one character that names no character.
    UnknownCharacterName,
    /// A token inside `#u8(` that is not an integer from 0 to 255.
    NotAByte,
    /// A `#!` that is not `#!fold-case` or `#!no-fold-case`.
    UnknownDirective,
    /// A `#n#` for a label not in scope.
    UndefinedLabel,
    /// A `#n=` whose datum reads as a reference to the same label, as in
    /// `#0=#0#` or `#0=#1=#0#`.
    LabelReferencesItself,
    /// A `#n=` for a label already in scope.
    DuplicateLabel,
}

/// A lowercase phrase naming the error.
impl fmt::Display for ReadErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let phrase = match self {
            Self::UnexpectedClose(bracket) => {
                return write!(f, "unexpected closing {}", bracket.name());
            }
            Self::MismatchedClose(bracket) => {
                return write!(f, "mismatched closing {}", bracket.name());
            }
            Self::UnexpectedDot => "unexpected dot",
            Self::DatumAfterTail => "datum after a dotted tail",
            Self::MissingDatum => "missing datum",
            Self::Unterminated(construct) => {
                return write!(f, "unterminated {}", construct.name());
            }
            Self::ReservedCharacter => "reserved character",
            Self::UnknownHashSyntax => "unknown # syntax",
            Self::InvalidIdentifier => "invalid identifier",
            Self::InvalidNumber => "invalid number",
            Self::UnrepresentableExact => "unrepresentable exact number",
            Self::UnknownEscape => "unknown escape",
            Self::MalformedHexEscape => "malformed hex escape",
            Self::NotAScalarValue => "not a unicode scalar value",
            Self::UnknownCharacterName => "unknown character name",
            Self::NotAByte => "not a byte",
            Self::UnknownDirective => "unknown directive",
            Self::UndefinedLabel => "undefined label",
            Self::LabelReferencesItself => "label references itself",
            Self::DuplicateLabel => "duplicate label",
        };
        f.write_str(phrase)
    }
}

impl ReadErrorKind {
    /// This error at byte offset `offset`.
    fn at(self, offset: usize) -> ReadError {
        ReadError { kind: self, offset }
    }
}

/// A construct that has an opening and a closing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Construct {
    /// `(`...`)` or `[`...`]`.
    List,
    /// `#(`...`)`.
    Vector,
    /// `#u8(`...`)`.
    Bytevector,
    /// `"`...`"`.
    String,
    /// `|`...`|`.
    Identifier,
    /// `#|`...`|#`.
    BlockComment,
}

impl Construct {
    fn name(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Vector => "vector",
            Self::Bytevector => "bytevector",
            Self::String => "string",
            Self::Identifier => "identifier",
            Self::BlockComment => "block comment",
        }
    }
}

/// The kind of bracket a list opens and closes with. A vector and a
/// bytevector open with a parenthesis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bracket {
    /// `(` and `)`.
    Parenthesis,
    /// `[` and `]`.
    Square,
}

impl Bracket {
    fn name(self) -> &'static str {
        match self {
            Self::Parenthesis => "parenthesis",
            Self::Square => "bracket",
        }
    }
}

/// Where a reader gets its text, when the text is not all there at the start.
pub(crate) trait Source {
    /// The input that has arrived, from where the read starts. It only
    /// grows: after [`Source::more`], it starts with what it was before.
    fn text(&self) -> &str;

    /// Waits for more input and appends it. `true` means [`Source::text`]
    /// grew. `false` means the input has ended, and every later call
    /// returns `false` too.
    fn more(&mut self) -> bool;

    /// The offset of the first byte at or after `from`, a byte of the text
    /// already, for which `stop` holds. When the input ends first, the end
    /// of the text. A scan that runs out of text waits for more and goes on
    /// from where the text ended, so it passes each byte once.
    fn find(&mut self, mut from: usize, stop: impl Fn(u8) -> bool) -> usize
    where
        Self: Sized,
    {
        loop {
            let text = self.text().as_bytes();
            let found = text[from..].iter().position(|&byte| stop(byte));
            let end = found.map_or(text.len(), |run| from + run);
            if found.is_some() || !self.more() {
                return end;
            }
            from = end;
        }
    }
}

/// What one read gives: the next datum with the spans of what it
/// allocated, `None` at the end of the input, or the error that stopped the
/// reader.
pub(crate) type ReadResult = Result<Option<(Value, SpanTable)>, ReadError>;

/// What a reader reads: a text that is all there, or a [`Source`].
pub(crate) enum Input<'src> {
    Whole(&'src str),
    Stream(&'src mut dyn Source),
}

impl Source for Input<'_> {
    fn text(&self) -> &str {
        match self {
            Self::Whole(text) => text,
            Self::Stream(source) => source.text(),
        }
    }

    fn more(&mut self) -> bool {
        match self {
            Self::Whole(_) => false,
            Self::Stream(source) => source.more(),
        }
    }
}

/// The text between the quotes of a string or `|...|` identifier: its range
/// in the source when it holds no escape and no CR, or what its escapes and
/// CRs decode to.
enum Delimited {
    Plain(Range<usize>),
    Decoded(String),
}

/// Reads the datums of one source text in order.
pub struct Reader<'src> {
    input: Input<'src>,
    state: State,
}

/// What a reader keeps besides its input.
#[derive(Default)]
struct State {
    /// The byte offset reading continues from.
    position: usize,
    /// Whether character names and identifiers outside vertical lines are
    /// case-folded.
    folds_case: bool,
    frames: Vec<Frame>,
    /// The pending elements of every open list and vector, innermost last.
    elements: Vec<Datum>,
    objects: Objects,
    /// The openings of the block comments being skipped, innermost last.
    comment_opens: Vec<usize>,
    /// The error that stopped the reader.
    error: Option<ReadError>,
    #[cfg(test)]
    stats: ReaderStats,
}

/// The work a reader did, which tests bound.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct ReaderStats {
    /// How many heap locations resolving labels has read or written.
    pub(crate) label_accesses: usize,
    /// How many bytes the scans have passed, a byte once per scan.
    pub(crate) examined: usize,
}

/// What a port keeps of its reader between two reads: the reader's stacks,
/// empty, with their capacity.
#[derive(Default)]
pub(crate) struct Stacks(State);

impl Stacks {
    /// The bytes of storage the stacks hold.
    pub(crate) fn capacity_bytes(&self) -> usize {
        let state = &self.0;
        let labels = &state.objects.labels;
        state.frames.capacity() * mem::size_of::<Frame>()
            + state.elements.capacity() * mem::size_of::<Datum>()
            + state.comment_opens.capacity() * mem::size_of::<usize>()
            + labels.names.capacity() * mem::size_of::<(Rc<str>, usize)>()
            + labels.entries.capacity() * mem::size_of::<Opened>()
    }
}

/// A construct whose datum is not complete yet. Each `start` is the offset
/// of its first character, and each `base` the element stack length where
/// its elements begin.
enum Frame {
    List {
        start: usize,
        base: usize,
        bracket: Bracket,
        end: ListEnd,
    },
    Vector {
        start: usize,
        base: usize,
    },
    /// `bytes` are its elements so far.
    Bytevector {
        start: usize,
        bytes: Vec<u8>,
    },
    /// Wraps the next datum as `(symbol datum)`.
    Abbreviation {
        start: usize,
        symbol: Symbol,
    },
    /// Defines the label whose entry is `entry` as the next datum.
    Label {
        start: usize,
        entry: usize,
    },
    /// Drops the next datum and closes the scope of the labels opened in it.
    /// `labels` is the label entry count when the frame opened.
    DatumComment {
        start: usize,
        labels: usize,
    },
}

/// How far an open list has read past its elements.
#[derive(Clone, Copy)]
enum ListEnd {
    /// No dot yet.
    Open,
    /// A dot at offset `dot`, with no tail read yet.
    AfterDot { dot: usize },
    /// The datum after the dot.
    Tail(Item),
}

impl Frame {
    /// The error for this frame's construct ending before it is complete.
    fn unfinished(&self) -> ReadError {
        let (kind, offset) = match *self {
            Self::List { start, .. } => (ReadErrorKind::Unterminated(Construct::List), start),
            Self::Vector { start, .. } => (ReadErrorKind::Unterminated(Construct::Vector), start),
            Self::Bytevector { start, .. } => {
                (ReadErrorKind::Unterminated(Construct::Bytevector), start)
            }
            Self::Abbreviation { start, .. }
            | Self::Label { start, .. }
            | Self::DatumComment { start, .. } => (ReadErrorKind::MissingDatum, start),
        };
        kind.at(offset)
    }
}

/// A completed datum and the source range of its text, including any
/// abbreviation or label prefix.
struct Datum {
    item: Item,
    span: Range<usize>,
}

/// What a completed datum stands for.
#[derive(Clone, Copy)]
enum Item {
    Value(Value),
    /// A reference, at `offset`, to the label of entry `entry` while that
    /// label's datum is still open.
    Hole {
        entry: usize,
        offset: usize,
    },
}

impl Item {
    /// The value a container stores for this item. A hole stores
    /// `Unspecified` until its label is defined.
    fn stored_value(self) -> Value {
        match self {
            Self::Value(value) => value,
            Self::Hole { .. } => Value::Unspecified,
        }
    }
}

/// The labels in scope in the outermost datum being read.
#[derive(Default)]
struct Labels {
    /// Each open label's name and its entry.
    names: FxHashMap<Rc<str>, usize>,
    /// The labels in the order they opened.
    entries: Vec<Opened>,
}

/// A label opened in the datum being read.
struct Opened {
    /// Its digits, with leading zeros stripped.
    name: Rc<str>,
    state: Entry,
}

/// What a label stands for.
enum Entry {
    /// The label's datum is still open. `patches` are the slots that refer
    /// to it.
    Pending {
        patches: Vec<Location>,
    },
    Defined(Value),
}

/// A slot of a heap object.
#[derive(Clone, Copy)]
enum Location {
    Car(Writable<PairHandle>),
    Cdr(Writable<PairHandle>),
    Element(Writable<VectorHandle>, usize),
}

/// Allocates the objects of a read. Each one's span is recorded when the
/// reader records spans, and each slot filled from an [`Item`] that is a
/// hole is registered with the labels.
#[derive(Default)]
struct Objects {
    /// The spans of the objects the read in progress allocated, when the
    /// reader records them.
    spans: Option<SpanTable>,
    labels: Labels,
}

impl Objects {
    /// The objects of a reader that records spans.
    fn recording() -> Self {
        Self {
            spans: Some(SpanTable::default()),
            labels: Labels::default(),
        }
    }

    fn record(&mut self, object: impl Into<HeapRef>, span: Range<usize>) {
        if let Some(spans) = &mut self.spans {
            spans.record(object, span);
        }
    }

    fn pair(&mut self, heap: &mut Heap, car: Item, cdr: Item, span: Range<usize>) -> PairHandle {
        let pair = heap.fresh_pair(car.stored_value(), cdr.stored_value());
        self.record(pair.handle(), span);
        self.labels.register(car, Location::Car(pair));
        self.labels.register(cdr, Location::Cdr(pair));
        pair.handle()
    }

    fn vector(&mut self, heap: &mut Heap, elements: &[Datum], span: Range<usize>) -> VectorHandle {
        let values = elements.iter().map(|element| element.item.stored_value());
        let vector = heap.fresh_vector(values.collect());
        self.record(vector.handle(), span);
        for (index, element) in elements.iter().enumerate() {
            self.labels
                .register(element.item, Location::Element(vector, index));
        }
        vector.handle()
    }

    fn bytevector(
        &mut self,
        heap: &mut Heap,
        bytes: Vec<u8>,
        span: Range<usize>,
    ) -> BytevectorHandle {
        let bytevector = heap.alloc_bytevector(bytes);
        self.record(bytevector, span);
        bytevector
    }
}

impl Labels {
    /// Opens the label `name`, whose `#` is at `start`, and returns its entry.
    fn open(&mut self, name: &str, start: usize) -> Result<usize, ReadError> {
        let entry = self.entries.len();
        let name: Rc<str> = Rc::from(name);
        match self.names.entry(Rc::clone(&name)) {
            hash_map::Entry::Occupied(_) => Err(ReadErrorKind::DuplicateLabel.at(start)),
            hash_map::Entry::Vacant(vacant) => {
                vacant.insert(entry);
                self.entries.push(Opened {
                    name,
                    state: Entry::Pending {
                        patches: Vec::new(),
                    },
                });
                Ok(entry)
            }
        }
    }

    /// What the reference `#name#` at `start` reads as.
    fn reference(&self, name: &str, start: usize) -> Result<Item, ReadError> {
        let &entry = self
            .names
            .get(name)
            .ok_or(ReadErrorKind::UndefinedLabel.at(start))?;
        Ok(match self.entries[entry].state {
            Entry::Defined(value) => Item::Value(value),
            Entry::Pending { .. } => Item::Hole {
                entry,
                offset: start,
            },
        })
    }

    /// Records that the slot at `location` holds `item`, so that a hole's
    /// slot is written when its label is defined.
    fn register(&mut self, item: Item, location: Location) {
        if let Item::Hole { entry, .. } = item {
            self.patches(entry).push(location);
        }
    }

    /// Makes the label of entry `entry` another name for the open label of
    /// entry `target`.
    fn alias(&mut self, entry: usize, target: usize) {
        let moved = mem::take(self.patches(entry));
        self.patches(target).extend(moved);
        let name = Rc::clone(&self.entries[entry].name);
        self.names.insert(name, target);
    }

    /// Defines the label of entry `entry` as `value` and returns the slots
    /// that refer to it.
    fn define(&mut self, entry: usize, value: Value) -> Vec<Location> {
        match mem::replace(&mut self.entries[entry].state, Entry::Defined(value)) {
            Entry::Pending { patches } => patches,
            Entry::Defined(_) => unreachable!("only a label's own frame defines it"),
        }
    }

    fn patches(&mut self, entry: usize) -> &mut Vec<Location> {
        match &mut self.entries[entry].state {
            Entry::Pending { patches } => patches,
            Entry::Defined(_) => unreachable!("a hole names an open label"),
        }
    }

    /// Closes the scope of every label opened since there were `mark`
    /// entries. Every name maps to an entry opened under that name, aliases
    /// included, so removing those names leaves the labels opened before.
    fn close_scope(&mut self, mark: usize) {
        for opened in self.entries.drain(mark..) {
            self.names.remove(&opened.name);
        }
    }
}

enum Token {
    /// `)` or `]`.
    Close(Bracket),
    /// A lone `.`.
    Dot,
    /// `#;`.
    DatumComment,
    Datum(DatumStart),
}

/// A token that starts a datum, or is one. A label carries the range of its
/// digits in the text, leading zeros stripped, which stays valid because the
/// text only grows.
enum DatumStart {
    List(Bracket),
    Vector,
    Bytevector,
    Abbreviation(Symbol),
    /// `#n=`.
    Label(Range<usize>),
    /// `#n#`.
    Reference(Range<usize>),
    Atom(Value),
}

/// A reader of a text between two of its datums, which a frame keeps
/// to read the text one datum per round with one reader's buffers.
pub(crate) struct Suspended {
    state: State,
}

impl Suspended {
    /// The reader of a text from its start, as if it began with
    /// `#!fold-case` when `fold_case` is set.
    pub(crate) fn new(fold_case: bool) -> Self {
        Self {
            state: State {
                folds_case: fold_case,
                objects: Objects::recording(),
                ..State::default()
            },
        }
    }

    /// Reads the next datum of `text`, the text it was made for, from where
    /// the last read stopped, as [`Reader::read`] does.
    pub(crate) fn read_next(&mut self, heap: &mut Heap, text: &str) -> ReadResult {
        let mut reader = Reader {
            input: Input::Whole(text),
            state: mem::take(&mut self.state),
        };
        let read = reader.read(heap);
        self.state = reader.state;
        read
    }
}

impl<'src> Reader<'src> {
    pub fn new(source: &'src str) -> Self {
        Self {
            input: Input::Whole(source),
            state: State {
                objects: Objects::recording(),
                ..State::default()
            },
        }
    }

    /// The reader of one `read` call on a port: `input` is the port's
    /// unread input, a whole text when it cannot grow, `fold_case` the
    /// port's fold state, and `stacks` what the port kept of its last
    /// reader. It records no spans, which only compilation reads, so each of
    /// its reads returns an empty table.
    pub(crate) fn over(input: Input<'src>, fold_case: bool, stacks: Stacks) -> Self {
        let mut state = stacks.0;
        state.folds_case = fold_case;
        Self { input, state }
    }

    /// The stacks the port of [`Reader::over`] keeps for its next read. A
    /// read that failed may leave constructs open, which go.
    pub(crate) fn into_stacks(self) -> Stacks {
        let mut state = self.state;
        state.position = 0;
        state.error = None;
        state.frames.clear();
        state.elements.clear();
        state.comment_opens.clear();
        state.objects.labels.close_scope(0);
        #[cfg(test)]
        {
            state.stats = ReaderStats::default();
        }
        Stacks(state)
    }

    /// The byte offset reading continues from. After a read that failed it
    /// is past the token the error is about, or at the end of the text when
    /// the text ends inside that token.
    pub(crate) fn position(&self) -> usize {
        self.state.position
    }

    /// Whether character names and identifiers outside vertical lines are
    /// case-folded.
    pub(crate) fn folds_case(&self) -> bool {
        self.state.folds_case
    }

    /// What this reader did.
    #[cfg(test)]
    pub(crate) fn stats(&self) -> &ReaderStats {
        &self.state.stats
    }

    /// The text that has arrived.
    fn text(&self) -> &str {
        self.input.text()
    }

    /// The part of the text `range` names.
    fn slice(&self, range: Range<usize>) -> &str {
        &self.input.text()[range]
    }

    /// Waits for input until the text is `len` bytes long. `false` when the
    /// input ended first.
    fn reach(&mut self, len: usize) -> bool {
        while self.input.text().len() < len {
            if !self.input.more() {
                return false;
            }
        }
        true
    }

    /// The byte at `at`, once it has arrived. `None` when the input ends
    /// before it.
    fn byte(&mut self, at: usize) -> Option<u8> {
        self.reach(at + 1).then(|| self.input.text().as_bytes()[at])
    }

    /// Whether the text at `at` starts with `prefix`, ASCII case aside. It
    /// waits for a byte only while the ones before it match.
    fn follows(&mut self, at: usize, prefix: &[u8]) -> bool {
        prefix.iter().enumerate().all(|(offset, want)| {
            self.byte(at + offset)
                .is_some_and(|b| b.eq_ignore_ascii_case(want))
        })
    }

    /// [`Source::find`] over the reader's input, counting the bytes it
    /// passes.
    fn find(&mut self, from: usize, stop: impl Fn(u8) -> bool) -> usize {
        let end = self.input.find(from, stop);
        #[cfg(test)]
        {
            self.state.stats.examined += end - from;
        }
        end
    }

    /// This reader, set to read as if its source began with `#!fold-case`.
    pub fn folding_case(mut self) -> Self {
        self.state.folds_case = true;
        self
    }

    /// Reads the next datum, with the source range of each object the read
    /// allocated. `Ok(None)` means only intertoken space is left.
    pub fn read(&mut self, heap: &mut Heap) -> ReadResult {
        if let Some(error) = self.state.error {
            return Err(error);
        }
        let result = self.read_datum(heap);
        let spans = self
            .state
            .objects
            .spans
            .as_mut()
            .map(SpanTable::take)
            .unwrap_or_default();
        match result {
            Ok(datum) => Ok(datum.map(|datum| (datum, spans))),
            Err(error) => {
                self.state.error = Some(error);
                Err(error)
            }
        }
    }

    fn read_datum(&mut self, heap: &mut Heap) -> Result<Option<Value>, ReadError> {
        loop {
            self.skip_atmosphere()?;
            let start = self.state.position;
            let Some(token) = self.token(heap)? else {
                return self
                    .state
                    .frames
                    .last()
                    .map_or(Ok(None), |frame| Err(frame.unfinished()));
            };
            let completed = match token {
                Token::Close(bracket) => Some(self.close(heap, start, bracket)?),
                Token::Dot => {
                    self.dot(start)?;
                    None
                }
                Token::DatumComment => {
                    self.state.frames.push(Frame::DatumComment {
                        start,
                        labels: self.state.objects.labels.entries.len(),
                    });
                    None
                }
                Token::Datum(datum) => self.start_datum(start, datum)?,
            };
            let Some(datum) = completed else {
                continue;
            };
            let value = self.deliver(heap, datum)?;
            if self.state.frames.is_empty() {
                self.state.objects.labels.close_scope(0);
            }
            if value.is_some() {
                return Ok(value);
            }
        }
    }

    /// Opens the frame `datum` starts, or returns `datum` when it is a whole
    /// atom or a label reference.
    fn start_datum(&mut self, start: usize, datum: DatumStart) -> Result<Option<Datum>, ReadError> {
        if let Some(Frame::List {
            end: ListEnd::Tail(_),
            ..
        }) = self.state.frames.last()
        {
            return Err(ReadErrorKind::DatumAfterTail.at(start));
        }
        let base = self.state.elements.len();
        let frame = match datum {
            DatumStart::List(bracket) => Frame::List {
                start,
                base,
                bracket,
                end: ListEnd::Open,
            },
            DatumStart::Vector => Frame::Vector { start, base },
            DatumStart::Bytevector => Frame::Bytevector {
                start,
                bytes: Vec::new(),
            },
            DatumStart::Abbreviation(symbol) => Frame::Abbreviation { start, symbol },
            DatumStart::Label(name) => Frame::Label {
                start,
                entry: self
                    .state
                    .objects
                    .labels
                    .open(&self.input.text()[name], start)?,
            },
            DatumStart::Reference(name) => {
                return Ok(Some(Datum {
                    item: self
                        .state
                        .objects
                        .labels
                        .reference(&self.input.text()[name], start)?,
                    span: start..self.state.position,
                }));
            }
            DatumStart::Atom(value) => {
                return Ok(Some(Datum {
                    item: Item::Value(value),
                    span: start..self.state.position,
                }));
            }
        };
        self.state.frames.push(frame);
        Ok(None)
    }

    /// Hands a completed datum to the frames, innermost first, and returns it
    /// once no frame is left to take it.
    fn deliver(&mut self, heap: &mut Heap, mut datum: Datum) -> Result<Option<Value>, ReadError> {
        loop {
            let Some(frame) = self.state.frames.last_mut() else {
                let Item::Value(value) = datum.item else {
                    unreachable!("a hole's label frame is below it");
                };
                return Ok(Some(value));
            };
            match frame {
                Frame::List {
                    end: end @ ListEnd::AfterDot { .. },
                    ..
                } => {
                    *end = ListEnd::Tail(datum.item);
                    return Ok(None);
                }
                Frame::List {
                    end: ListEnd::Tail(_),
                    ..
                } => unreachable!("a datum after a dotted tail fails where it starts"),
                Frame::List {
                    end: ListEnd::Open, ..
                }
                | Frame::Vector { .. } => {
                    self.state.elements.push(datum);
                    return Ok(None);
                }
                Frame::Bytevector { bytes, .. } => {
                    let byte = datum.item.stored_value().byte();
                    bytes.push(byte.ok_or(ReadErrorKind::NotAByte.at(datum.span.start))?);
                    return Ok(None);
                }
                Frame::Abbreviation { start, symbol } => {
                    let (start, symbol) = (*start, Value::Symbol(*symbol));
                    self.state.frames.pop();
                    let span = start..datum.span.end;
                    let objects = &mut self.state.objects;
                    let operand =
                        objects.pair(heap, datum.item, Item::Value(Value::EmptyList), datum.span);
                    let outer = objects.pair(
                        heap,
                        Item::Value(symbol),
                        Item::Value(Value::Pair(operand)),
                        span.clone(),
                    );
                    datum = Datum {
                        item: Item::Value(Value::Pair(outer)),
                        span,
                    };
                }
                Frame::Label { start, entry } => {
                    let (start, entry) = (*start, *entry);
                    self.state.frames.pop();
                    match datum.item {
                        Item::Value(value) => self.define_label(heap, entry, value),
                        Item::Hole {
                            entry: target,
                            offset,
                        } if target == entry => {
                            return Err(ReadErrorKind::LabelReferencesItself.at(offset));
                        }
                        Item::Hole { entry: target, .. } => {
                            self.state.objects.labels.alias(entry, target)
                        }
                    }
                    datum.span = start..datum.span.end;
                }
                Frame::DatumComment { labels, .. } => {
                    let labels = *labels;
                    self.state.frames.pop();
                    self.state.objects.labels.close_scope(labels);
                    return Ok(None);
                }
            }
        }
    }

    /// Closes the innermost frame at the closing `bracket` at `offset` and
    /// builds its object.
    fn close(
        &mut self,
        heap: &mut Heap,
        offset: usize,
        bracket: Bracket,
    ) -> Result<Datum, ReadError> {
        let frame = self
            .state
            .frames
            .pop()
            .ok_or(ReadErrorKind::UnexpectedClose(bracket).at(offset))?;
        let closes = |opened: Bracket| {
            if opened == bracket {
                Ok(())
            } else {
                Err(ReadErrorKind::MismatchedClose(bracket).at(offset))
            }
        };
        let close = offset + 1;
        let objects = &mut self.state.objects;
        let (start, item) = match frame {
            Frame::List {
                start,
                base,
                bracket: opened,
                end,
            } => {
                closes(opened)?;
                let tail = match end {
                    ListEnd::Open => Item::Value(Value::EmptyList),
                    ListEnd::Tail(tail) => tail,
                    ListEnd::AfterDot { dot } => {
                        return Err(ReadErrorKind::MissingDatum.at(dot));
                    }
                };
                let list = self.state.elements.drain(base..).enumerate().rev().fold(
                    tail,
                    |rest, (index, element)| {
                        let pair_start = if index == 0 {
                            start
                        } else {
                            element.span.start
                        };
                        let pair = objects.pair(heap, element.item, rest, pair_start..close);
                        Item::Value(Value::Pair(pair))
                    },
                );
                (start, list)
            }
            Frame::Vector { start, base } => {
                closes(Bracket::Parenthesis)?;
                let vector = objects.vector(heap, &self.state.elements[base..], start..close);
                self.state.elements.truncate(base);
                (start, Item::Value(Value::Vector(vector)))
            }
            Frame::Bytevector { start, bytes } => {
                closes(Bracket::Parenthesis)?;
                let bytevector = objects.bytevector(heap, bytes, start..close);
                (start, Item::Value(Value::Bytevector(bytevector)))
            }
            Frame::Abbreviation { .. } | Frame::Label { .. } | Frame::DatumComment { .. } => {
                return Err(frame.unfinished());
            }
        };
        Ok(Datum {
            item,
            span: start..close,
        })
    }

    /// Defines the label of entry `entry` as `value` and writes `value` into
    /// every slot that refers to it.
    fn define_label(&mut self, heap: &mut Heap, entry: usize, value: Value) {
        for location in self.state.objects.labels.define(entry, value) {
            match location {
                Location::Car(pair) => heap.store_car(pair, value),
                Location::Cdr(pair) => heap.store_cdr(pair, value),
                Location::Element(vector, index) => heap.store_element(vector, index, value),
            }
            #[cfg(test)]
            {
                self.state.stats.label_accesses += 1;
            }
        }
    }

    /// Marks the dot at `offset` in the innermost list.
    fn dot(&mut self, offset: usize) -> Result<(), ReadError> {
        match self.state.frames.last_mut() {
            Some(Frame::List {
                base,
                end: end @ ListEnd::Open,
                ..
            }) if self.state.elements.len() > *base => {
                *end = ListEnd::AfterDot { dot: offset };
                Ok(())
            }
            _ => Err(ReadErrorKind::UnexpectedDot.at(offset)),
        }
    }

    /// Skips whitespace, line comments, block comments and the fold-case
    /// directives.
    fn skip_atmosphere(&mut self) -> Result<(), ReadError> {
        while let Some(byte) = self.byte(self.state.position) {
            match byte {
                byte if is_whitespace(byte) => {
                    self.state.position =
                        self.find(self.state.position, |byte| !is_whitespace(byte));
                }
                b';' => {
                    self.state.position =
                        self.find(self.state.position, |byte| matches!(byte, b'\n' | b'\r'));
                }
                b'#' => match self.byte(self.state.position + 1) {
                    Some(b'|') => self.skip_block_comment()?,
                    Some(b'!') => self.read_directive()?,
                    _ => return Ok(()),
                },
                _ => return Ok(()),
            }
        }
        Ok(())
    }

    /// Reads the `#!fold-case` or `#!no-fold-case` directive at the reader's
    /// position and sets the fold state. The name matches ASCII
    /// case-insensitively.
    fn read_directive(&mut self) -> Result<(), ReadError> {
        let start = self.state.position;
        let name = self.scan_atom(start + 2);
        let name = self.slice(name);
        self.state.folds_case = if name.eq_ignore_ascii_case("fold-case") {
            true
        } else if name.eq_ignore_ascii_case("no-fold-case") {
            false
        } else {
            return Err(ReadErrorKind::UnknownDirective.at(start));
        };
        Ok(())
    }

    /// Skips the block comment opening at the reader's position, with every
    /// comment nested in it.
    fn skip_block_comment(&mut self) -> Result<(), ReadError> {
        let open = self.state.position;
        self.state.comment_opens.push(open);
        let mut position = open + 2;
        while let Some(&innermost) = self.state.comment_opens.last() {
            position = self.find(position, |byte| matches!(byte, b'|' | b'#'));
            if !self.reach(position + 2) {
                self.state.position = self.text().len();
                return Err(ReadErrorKind::Unterminated(Construct::BlockComment).at(innermost));
            }
            match &self.text().as_bytes()[position..position + 2] {
                b"|#" => {
                    self.state.comment_opens.pop();
                    position += 2;
                }
                b"#|" => {
                    self.state.comment_opens.push(position);
                    position += 2;
                }
                _ => position += 1,
            }
        }
        self.state.position = position;
        Ok(())
    }

    /// Lexes the token at the reader's position, or `None` at end of input.
    fn token(&mut self, heap: &mut Heap) -> Result<Option<Token>, ReadError> {
        let start = self.state.position;
        let Some(first) = self.byte(start) else {
            return Ok(None);
        };
        let in_bytevector = matches!(self.state.frames.last(), Some(Frame::Bytevector { .. }));
        let abbreviation = |symbol| Token::Datum(DatumStart::Abbreviation(symbol));
        let (length, token) = match first {
            b')' => (1, Token::Close(Bracket::Parenthesis)),
            b']' => (1, Token::Close(Bracket::Square)),
            _ if in_bytevector => return self.byte_token(heap, start).map(Some),
            b'(' => (1, Token::Datum(DatumStart::List(Bracket::Parenthesis))),
            b'[' => (1, Token::Datum(DatumStart::List(Bracket::Square))),
            b'\'' => (1, abbreviation(Symbol::QUOTE)),
            b'`' => (1, abbreviation(Symbol::QUASIQUOTE)),
            b',' if self.follows(start + 1, b"@") => (2, abbreviation(Symbol::UNQUOTE_SPLICING)),
            b',' => (1, abbreviation(Symbol::UNQUOTE)),
            b'{' | b'}' => {
                self.state.position = start + 1;
                return Err(ReadErrorKind::ReservedCharacter.at(start));
            }
            b'"' => return self.string_token(heap).map(Some),
            b'|' => return self.symbol_token(heap).map(Some),
            b'#' => return self.hash_token(heap).map(Some),
            _ => return self.atom_token(heap).map(Some),
        };
        self.state.position += length;
        Ok(Some(token))
    }

    /// Lexes the token at `start`, directly inside `#u8(` and not a closing
    /// bracket.
    fn byte_token(&mut self, heap: &mut Heap, start: usize) -> Result<Token, ReadError> {
        if self.follows(start, b"#;") {
            return self.hash_token(heap);
        }
        let atom = self.scan_atom(start);
        number(self.slice(atom), start).unwrap_or(Err(ReadErrorKind::NotAByte.at(start)))
    }

    /// Lexes a string token and allocates the string.
    fn string_token(&mut self, heap: &mut Heap) -> Result<Token, ReadError> {
        let start = self.state.position;
        let string = match self.delimited(Delimiter::Quote)? {
            Delimited::Plain(range) => heap.alloc_str(self.slice(range)),
            Delimited::Decoded(text) => heap.alloc_string(text),
        };
        let span = start..self.state.position;
        self.state.objects.record(string, span);
        Ok(Token::Datum(DatumStart::Atom(Value::String(string))))
    }

    /// Lexes a `|...|` identifier, which keeps its case under fold-case.
    /// R7RS §2.1 makes `#!fold-case` fold "subsequent identifiers and
    /// character names", and writes this form of identifier as "a sequence
    /// of zero or more characters enclosed within vertical lines (|),
    /// analogous to string literals", whose characters are not folded.
    fn symbol_token(&mut self, heap: &mut Heap) -> Result<Token, ReadError> {
        let symbol = self.bar_symbol(heap)?;
        Ok(Token::Datum(DatumStart::Atom(Value::Symbol(symbol))))
    }

    /// The symbol a `|...|` name at the reader's position is, with its
    /// escapes decoded and its case kept.
    fn bar_symbol(&mut self, heap: &mut Heap) -> Result<Symbol, ReadError> {
        Ok(match self.delimited(Delimiter::Bar)? {
            Delimited::Plain(range) => heap.intern(self.slice(range)),
            Delimited::Decoded(name) => heap.intern(&name),
        })
    }

    /// The symbol an `atom` that `classify_atom` calls an identifier is,
    /// under the fold state.
    fn identifier_symbol(&self, heap: &mut Heap, atom: &str) -> Symbol {
        heap.intern(&self.folded(atom))
    }

    /// Lexes the `#:` token at the reader's position: a keyword object
    /// named by an identifier of either form, folded as that identifier
    /// would be.
    fn keyword_token(&mut self, heap: &mut Heap) -> Result<Token, ReadError> {
        let start = self.state.position;
        let name = start + 2;
        let symbol = if self.byte(name) == Some(b'|') {
            self.state.position = name;
            self.bar_symbol(heap)?
        } else {
            let atom = self.scan_atom(start);
            let atom = &self.slice(atom)[2..];
            if !matches!(classify_atom(atom), Atom::Identifier) {
                return Err(ReadErrorKind::UnknownHashSyntax.at(start));
            }
            self.identifier_symbol(heap, atom)
        };
        Ok(Token::Datum(DatumStart::Atom(Value::Keyword(symbol))))
    }

    /// Reads the text from the `delimiter` at the reader's position to the
    /// next one, decoding escapes, and continues reading after it. After an
    /// escape that fails, the text is scanned to its closing delimiter and
    /// the read fails with that first escape's error.
    fn delimited(&mut self, delimiter: Delimiter) -> Result<Delimited, ReadError> {
        let open = self.state.position;
        let content = open + 1;
        let quote = delimiter.byte();
        let is_special = |byte: u8| {
            byte == quote || byte == b'\\' || (byte == b'\r' && delimiter.normalizes_line_endings())
        };
        // The text read so far, from the first escape or CR on.
        let mut decoded: Option<String> = None;
        // Past the first escape that failed, nothing is decoded, and a
        // backslash only escapes the byte after it.
        let mut failed: Option<ReadError> = None;
        let mut at = content;
        loop {
            let special = self.find(at, is_special);
            let Some(&byte) = self.text().as_bytes().get(special) else {
                self.state.position = special;
                return Err(
                    failed.unwrap_or(ReadErrorKind::Unterminated(delimiter.construct()).at(open))
                );
            };
            if failed.is_none()
                && let Some(text) = &mut decoded
            {
                text.push_str(&self.input.text()[at..special]);
            }
            if byte == quote {
                self.state.position = special + 1;
                return match failed {
                    Some(error) => Err(error),
                    None => {
                        Ok(decoded.map_or(Delimited::Plain(content..special), Delimited::Decoded))
                    }
                };
            }
            if failed.is_none() {
                let escape = match byte {
                    b'\\' => self.decode_escape(special + 1, delimiter),
                    // A CR in a string.
                    _ => Ok((Some('\n'), self.skip_lf(special + 1))),
                };
                match escape {
                    Ok((piece, next)) => {
                        decoded
                            .get_or_insert_with(|| self.input.text()[content..special].to_owned())
                            .extend(piece);
                        at = next;
                        continue;
                    }
                    Err(kind) => {
                        let offset = if matches!(kind, ReadErrorKind::Unterminated(_)) {
                            open
                        } else {
                            special
                        };
                        failed = Some(kind.at(offset));
                    }
                }
            }
            at = if byte == b'\\' && self.reach(special + 2) {
                special + 2
            } else {
                special + 1
            };
        }
    }

    /// Decodes the escape whose first byte after the backslash is at `at`,
    /// and returns the character it stands for, or `None` for a line
    /// continuation, with the offset where the text goes on. Reaching the
    /// end of input inside the escape is the delimiter's `Unterminated`.
    ///
    /// A `|...|` identifier takes every escape a string does except the line
    /// continuation, which stands for no character. §7.1.1's grammar admits
    /// only the hex escapes, the mnemonic escapes and `\|` there, but §2.1
    /// allows "the same escapes available in strings", and the reader accepts
    /// both.
    fn decode_escape(
        &mut self,
        at: usize,
        delimiter: Delimiter,
    ) -> Result<(Option<char>, usize), ReadErrorKind> {
        let unterminated = ReadErrorKind::Unterminated(delimiter.construct());
        let c = self.byte(at).ok_or(unterminated)?;
        if let Some(&(_, decoded)) = MNEMONIC_ESCAPES
            .iter()
            .find(|&&(letter, _)| letter == char::from(c))
        {
            return Ok((Some(decoded), at + 1));
        }
        let decoded = match c {
            b'|' | b'"' | b'\\' => char::from(c),
            b'x' | b'X' => {
                let digits = at + 1..self.find(at + 1, |byte| !byte.is_ascii_hexdigit());
                return match self.byte(digits.end) {
                    None => Err(unterminated),
                    Some(b';') if !digits.is_empty() => {
                        let end = digits.end + 1;
                        scalar_from_hex(self.slice(digits)).map(|c| (Some(c), end))
                    }
                    Some(_) => Err(ReadErrorKind::MalformedHexEscape),
                };
            }
            b' ' | b'\t' | b'\r' | b'\n' if delimiter.normalizes_line_endings() => {
                let (mut blank, mut at) = (c, at);
                while matches!(blank, b' ' | b'\t') {
                    at += 1;
                    blank = self.byte(at).ok_or(unterminated)?;
                }
                let after = match blank {
                    b'\n' => at + 1,
                    b'\r' => self.skip_lf(at + 1),
                    _ => return Err(ReadErrorKind::UnknownEscape),
                };
                let next = self.find(after, |byte| !matches!(byte, b' ' | b'\t'));
                return Ok((None, next));
            }
            _ => return Err(ReadErrorKind::UnknownEscape),
        };
        Ok((Some(decoded), at + 1))
    }

    /// The offset past the LF at `at`, or `at` when the byte there is none,
    /// so that a CRLF line ending is one line ending.
    fn skip_lf(&mut self, at: usize) -> usize {
        if self.byte(at) == Some(b'\n') {
            at + 1
        } else {
            at
        }
    }

    /// Lexes a token starting with `#`, other than a block comment or a directive.
    fn hash_token(&mut self, heap: &mut Heap) -> Result<Token, ReadError> {
        let start = self.state.position;
        let unknown = ReadErrorKind::UnknownHashSyntax.at(start);
        let after = start + 1;
        match self.byte(after).map(|byte| byte.to_ascii_lowercase()) {
            Some(b':') => self.keyword_token(heap),
            Some(b'(') => {
                self.state.position = after + 1;
                Ok(Token::Datum(DatumStart::Vector))
            }
            Some(b';') => {
                self.state.position = after + 1;
                Ok(Token::DatumComment)
            }
            Some(b'\\') => self.character_token(start),
            Some(b'0'..=b'9') => {
                let digits_end = self.find(after, |byte| !byte.is_ascii_digit());
                let zeros = self.text().as_bytes()[after..digits_end]
                    .iter()
                    .take_while(|&&digit| digit == b'0')
                    .count();
                let name = after + zeros..digits_end;
                let datum = match self.byte(digits_end) {
                    Some(b'=') => DatumStart::Label(name),
                    Some(b'#') => DatumStart::Reference(name),
                    _ => {
                        self.scan_atom(start);
                        return Err(unknown);
                    }
                };
                self.state.position = digits_end + 1;
                Ok(Token::Datum(datum))
            }
            Some(b'u') => {
                if self.follows(after, b"u8(") {
                    self.state.position = after + 3;
                    Ok(Token::Datum(DatumStart::Bytevector))
                } else {
                    self.scan_atom(start);
                    Err(unknown)
                }
            }
            Some(b't' | b'f') => {
                let atom = self.scan_atom(after);
                let atom = self.slice(atom);
                let is =
                    |names: [&str; 2]| names.iter().any(|name| atom.eq_ignore_ascii_case(name));
                let value = if is(["t", "true"]) {
                    true
                } else if is(["f", "false"]) {
                    false
                } else {
                    return Err(unknown);
                };
                Ok(Token::Datum(DatumStart::Atom(Value::Bool(value))))
            }
            _ => {
                let atom = self.scan_atom(start);
                number(self.slice(atom), start).unwrap_or(Err(unknown))
            }
        }
    }

    /// Lexes the `#\` token at `start`. The first character after it is the
    /// character, even when it is a delimiter.
    fn character_token(&mut self, start: usize) -> Result<Token, ReadError> {
        let first = start + 2;
        if self.byte(first).is_none() {
            self.state.position = self.text().len();
            return Err(ReadErrorKind::UnknownHashSyntax.at(start));
        }
        let token = self.scan_atom(first);
        let token = self.slice(token);
        let mut chars = token.chars();
        let c = match (chars.next(), chars.next()) {
            (Some(c), None) => c,
            _ => named_character(&self.folded(token)).map_err(|kind| kind.at(start))?,
        };
        Ok(Token::Datum(DatumStart::Atom(Value::Char(c))))
    }

    /// Lexes an atom that does not start with `#`.
    fn atom_token(&mut self, heap: &mut Heap) -> Result<Token, ReadError> {
        let start = self.state.position;
        let atom = self.scan_atom(start);
        let atom = self.slice(atom);
        match classify_atom(atom) {
            Atom::Dot => Ok(Token::Dot),
            Atom::Number(read) => number_token(read, start),
            Atom::Invalid => Err(ReadErrorKind::InvalidIdentifier.at(start)),
            Atom::Identifier => {
                let symbol = self.identifier_symbol(heap, atom);
                Ok(Token::Datum(DatumStart::Atom(Value::Symbol(symbol))))
            }
        }
    }

    /// Scans from `start` to the next delimiter or end of input, always
    /// taking the first character, and continues reading after it. Returns
    /// the range of the atom.
    fn scan_atom(&mut self, start: usize) -> Range<usize> {
        self.reach(start + 1);
        let first = self.text()[start..]
            .chars()
            .next()
            .map_or(0, char::len_utf8);
        let end = self.find(start + first, is_delimiter);
        self.state.position = end;
        start..end
    }

    /// `text` as the fold state reads it: case-folded while fold-case is on.
    fn folded<'a>(&self, text: &'a str) -> Cow<'a, str> {
        if self.state.folds_case {
            fold_text(text)
        } else {
            Cow::Borrowed(text)
        }
    }
}

/// The character `digits`, hexadecimal digits only, names. A value that is a
/// surrogate or past U+10FFFF, including one too large for `u32`, is
/// `NotAScalarValue`.
fn scalar_from_hex(digits: &str) -> Result<char, ReadErrorKind> {
    u32::from_str_radix(digits, 16)
        .ok()
        .and_then(char::from_u32)
        .ok_or(ReadErrorKind::NotAScalarValue)
}

/// The character a `#\` token longer than one character names: `x` and hex
/// digits, or one of the standard names.
fn named_character(token: &str) -> Result<char, ReadErrorKind> {
    if let Some(digits) = token.strip_prefix(['x', 'X'])
        && digits.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return scalar_from_hex(digits);
    }
    CHARACTER_NAMES
        .iter()
        .find(|&&(name, _)| name == token)
        .map(|&(_, c)| c)
        .ok_or(ReadErrorKind::UnknownCharacterName)
}

/// The number token for `atom`, which starts at `start`, or `None` when
/// `atom` is not number syntax.
fn number(atom: &str, start: usize) -> Option<Result<Token, ReadError>> {
    number_text::read(atom, Radix::Decimal).map(|read| number_token(read, start))
}

/// The token for a number read from the atom that starts at `start`.
fn number_token(read: Result<Value, ReadErrorKind>, start: usize) -> Result<Token, ReadError> {
    read.map(|value| Token::Datum(DatumStart::Atom(value)))
        .map_err(|kind| kind.at(start))
}

/// What an atom is: the text `atom_token` scans up to the next delimiter.
/// The printer writes a symbol bare only when its name classifies as an
/// `Identifier`.
pub(crate) enum Atom {
    Dot,
    /// Number syntax: the number, or why it names no supported number.
    Number(Result<Value, ReadErrorKind>),
    Identifier,
    Invalid,
}

/// Classifies `atom` in the order the reader decides: a lone `.`, then
/// number syntax, then an identifier.
pub(crate) fn classify_atom(atom: &str) -> Atom {
    if atom == "." {
        Atom::Dot
    } else if let Some(read) = number_text::read(atom, Radix::Decimal) {
        Atom::Number(read)
    } else if is_identifier(atom) {
        Atom::Identifier
    } else {
        Atom::Invalid
    }
}

/// The characters `#\` names with a word, in `named_character`'s lookup
/// order. The printer writes these characters by these names.
pub(crate) const CHARACTER_NAMES: [(&str, char); 9] = [
    ("alarm", '\x07'),
    ("backspace", '\x08'),
    ("delete", '\x7f'),
    ("escape", '\x1b'),
    ("newline", '\n'),
    ("null", '\0'),
    ("return", '\r'),
    ("space", ' '),
    ("tab", '\t'),
];

/// The letters after a backslash that stand for one control character, with
/// that character. The printer writes these characters as these escapes.
pub(crate) const MNEMONIC_ESCAPES: [(char, char); 5] = [
    ('a', '\x07'),
    ('b', '\x08'),
    ('t', '\t'),
    ('n', '\n'),
    ('r', '\r'),
];

/// The character a string or a `|...|` identifier is enclosed in. The
/// reader takes the same escapes in both but the line continuation, which
/// only a string takes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Delimiter {
    /// `"`, a string.
    Quote,
    /// `|`, an identifier.
    Bar,
}

impl Delimiter {
    /// The byte that opens and closes the text.
    pub(crate) fn byte(self) -> u8 {
        match self {
            Self::Quote => b'"',
            Self::Bar => b'|',
        }
    }

    fn construct(self) -> Construct {
        match self {
            Self::Quote => Construct::String,
            Self::Bar => Construct::Identifier,
        }
    }

    /// Whether the text reads a raw CR or CRLF as a linefeed and takes a
    /// backslash, intraline whitespace and a line ending as a line
    /// continuation, which a string does and an identifier does not.
    fn normalizes_line_endings(self) -> bool {
        self == Self::Quote
    }
}

const fn is_whitespace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r')
}

/// A delimiter of R7RS §7.1.1, or a square bracket. All are ASCII, so a byte
/// equal to one is never part of a multi-byte character.
const fn delimits(byte: u8) -> bool {
    is_whitespace(byte) || matches!(byte, b'|' | b'(' | b')' | b'[' | b']' | b'"' | b';')
}

/// [`delimits`] of every byte, so a scan tests each byte with one load.
const DELIMITERS: [bool; 256] = {
    let mut table = [false; 256];
    let mut byte = 0;
    while byte < table.len() {
        table[byte] = delimits(byte as u8);
        byte += 1;
    }
    table
};

fn is_delimiter(byte: u8) -> bool {
    DELIMITERS[usize::from(byte)]
}

/// Whether `atom` matches the identifier grammar of R7RS §7.1.1, other than
/// the `|...|` form.
fn is_identifier(atom: &str) -> bool {
    let mut chars = atom.chars();
    match chars.next() {
        Some(first) if is_initial(first) => chars.all(is_subsequent),
        Some('+' | '-') => match chars.next() {
            None => true,
            Some('.') => chars.next().is_some_and(is_dot_subsequent) && chars.all(is_subsequent),
            Some(second) => is_sign_subsequent(second) && chars.all(is_subsequent),
        },
        Some('.') => chars.next().is_some_and(is_dot_subsequent) && chars.all(is_subsequent),
        _ => false,
    }
}

/// A non-ASCII character is an initial when its role is [`Role::Initial`].
fn is_initial(c: char) -> bool {
    if c.is_ascii() {
        c.is_ascii_alphabetic()
            || matches!(
                c,
                '!' | '$' | '%' | '&' | '*' | '/' | ':' | '<' | '=' | '>' | '?' | '^' | '_' | '~'
            )
    } else {
        repertoire::role(c) == Some(Role::Initial)
    }
}

/// A non-ASCII character is a subsequent when it has a role.
fn is_subsequent(c: char) -> bool {
    if c.is_ascii() {
        is_initial(c) || c.is_ascii_digit() || matches!(c, '+' | '-' | '.' | '@')
    } else {
        repertoire::role(c).is_some()
    }
}

fn is_sign_subsequent(c: char) -> bool {
    is_initial(c) || matches!(c, '+' | '-' | '@')
}

fn is_dot_subsequent(c: char) -> bool {
    is_sign_subsequent(c) || c == '.'
}

/// The byte offset where each datum of `text` ends, in order, read one datum
/// per item, so text after the datums taken is never read. A read error is
/// the last item. An embedder's tests split a source into its top-level
/// forms with it.
#[cfg(any(test, feature = "test-util"))]
pub fn datum_ends(text: &str) -> impl Iterator<Item = Result<usize, ReadError>> + '_ {
    let mut heap = Heap::default();
    let mut reader = Reader::new(text);
    let mut failed = false;
    std::iter::from_fn(move || {
        if failed {
            return None;
        }
        let end = reader
            .read(&mut heap)
            .map(|datum| datum.map(|_| reader.position()))
            .transpose();
        failed = matches!(end, Some(Err(_)));
        end
    })
}

#[cfg(test)]
mod tests;

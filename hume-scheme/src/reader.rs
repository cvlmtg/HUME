//! The reader: turns source text into data, one datum per [`Reader::read`].
//!
//! A read runs one loop over tokens. Nesting lives on the reader's frame
//! stack, so input nested to any depth reads in constant Rust stack. A frame
//! is an open list, vector, bytevector, abbreviation (`'x`), datum comment
//! (`#;`) or datum label (`#n=`). Lists and vectors keep their pending
//! elements on one element stack that both share, each recording where its
//! own elements begin. A bytevector, which holds no other datum, keeps its
//! bytes in its frame. These stacks, and the stack of open block comments,
//! are empty between reads and keep their capacity, so a source of many
//! datums does not reallocate them per datum.
//!
//! A completed datum goes to the frame on top. A list, vector or bytevector
//! appends it, an abbreviation wraps it in a two-element list and passes that
//! on, a datum comment drops it, a label binds it and passes it on, and with
//! no frame open the read returns it.
//! A datum after a list's dotted tail fails where it starts, before any of it
//! is read.
//!
//! Strings and `|...|` identifiers are read by one function, `delimited`,
//! which owns their escapes. Every `\x<hex>;` escape and every `#\x<hex>`
//! character goes through `scalar_from_hex`. Inside `#u8(`, every token other
//! than `)` is lexed by `byte_token`, which admits only a datum comment and
//! number syntax, so any other token is a `NotAByte` error at its start. A
//! datum that reaches the bytevector must then be an integer from 0 to 255.
//!
//! The directives `#!fold-case` and `#!no-fold-case` are intertoken space that
//! sets the reader's fold state, which starts off and holds across reads.
//! While it is on, `folded` folds every identifier before it is interned, a
//! `|...|` identifier after its escapes are decoded, and a `#\` token longer
//! than one character before its name or hex digits are resolved.
//! One-character `#\` tokens, strings and numbers are never folded. Any other
//! `#!` is `UnknownDirective`.
//!
//! Allocation never collects, so the values on the element stack and in
//! frames need no rooting while a read runs.
//!
//! A reader reads a text that is all there, or a [`Source`] that supplies
//! more when the text runs out. The lexer is one code path for both: a scan
//! or a lookahead that reaches the end of the text undecided asks the source
//! for more through `reach`, `byte`, `follows` or `find`, and takes the end
//! of the text as the end of the input only once the source says it ended.
//! `find` continues an unbounded scan from where the text ended, so each byte
//! is scanned a bounded number of times whatever sizes the source delivers.
//! Nothing a reader keeps between two tokens borrows the text, which a source
//! may move when it grows: ranges are offsets, and label names are owned,
//! each held once and shared by its entry and its map key.
//!
//! The tokens R7RS §7.1.1 requires to end at a delimiter (identifiers,
//! numbers, booleans, characters, directives and `.`) are all scanned by
//! `scan_atom`, which stops at the next delimiter. An atom is a lone `.`,
//! number syntax (`number::read`), or an identifier, tested in that order. Number syntax that names no supported number is a number error,
//! never an identifier: `1+` fails to parse rather than reading as a symbol.
//!
//! A read error carries a byte offset into the source
//! ([`ReadError::offset`]). The first error stops the reader, and every later
//! read returns it, because no position to continue from is defined.
//!
//! Every object a read allocates is made by `Objects`, which records the
//! object's span in the reader's [`SpanTable`], which keeps the spans of
//! the last datum read. [`Reader::spans`] lends the table out. A span is a half-open byte range of the source. A list's first pair covers the whole
//! list, and a later pair covers from its element's datum to the closing
//! parenthesis. An abbreviation's outer pair covers the prefix and the datum,
//! and its inner pair covers the datum. A datum's span includes its
//! abbreviation or label prefix, while a labelled object's own span starts
//! after its `#n=`.
//!
//! A datum label `#n=` opens a frame that defines the label once its datum is
//! complete. A label's scope is the outermost datum it appears in, so the
//! label table is cleared whenever no frame is open. A datum comment's datum
//! sees the labels opened before it, and the labels it opens end with it.
//! Both scope ends run `Labels::close_scope`. A reference `#n#` to a
//! defined label reads as its object. A reference to a label whose datum is
//! still open reads as a hole: the container that takes it stores
//! `Unspecified` in that slot and records the slot's location with the label.
//! Defining the label writes the object into each recorded location, one
//! write per reference, so the cost does not grow with the size of the datum.
//! A label whose datum is a reference to another open label becomes another
//! name for that label, and its recorded locations move there. `Objects`
//! fills every container's slots from `Item`s and registers each hole, so no
//! slot that holds a hole goes unrecorded.

mod number;
mod repertoire;
mod spans;

pub(crate) use number::{INF_NAME, NAN_NAME, read as read_number};
pub use spans::SpanTable;

use std::borrow::Cow;
#[cfg(test)]
use std::cell::Cell;
use std::collections::hash_map;
use std::fmt;
use std::mem;
use std::ops::Range;
use std::rc::Rc;

use rustc_hash::FxHashMap;

use crate::case::fold_case;
use crate::heap::{BytevectorHandle, Heap, PairHandle, StringHandle, VectorHandle};
use crate::symbol::{Symbol, SymbolTable};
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
    /// A `)` with nothing open.
    UnexpectedClose,
    /// A `.` that does not follow an element of a list without a dot.
    UnexpectedDot,
    /// A datum after a list's dotted tail.
    DatumAfterTail,
    /// A prefix (`'`, `` ` ``, `,`, `,@`, `#;`, `#n=`) or a dot with no datum
    /// after it.
    MissingDatum,
    /// A construct still open at end of input.
    Unterminated(Construct),
    /// A token starting with `[`, `]`, `{` or `}`.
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
            Self::UnexpectedClose => "unexpected closing parenthesis",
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
    /// `(`...`)`.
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

/// What a reader reads: a text that is all there, or a [`Source`].
enum Input<'src> {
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
    /// Whether identifiers and character names are case-folded.
    fold_case: bool,
    frames: Vec<Frame>,
    /// The pending elements of every open list and vector, innermost last.
    elements: Vec<Datum>,
    labels: Labels,
    /// The openings of the block comments being skipped, innermost last.
    comment_opens: Vec<usize>,
    spans: SpanTable,
    /// The error that stopped the reader.
    error: Option<ReadError>,
    /// How many heap locations resolving labels has read or written.
    #[cfg(test)]
    label_accesses: usize,
    /// How many bytes the scans have passed, a byte once per scan.
    #[cfg(test)]
    examined: Cell<usize>,
}

/// A construct whose datum is not complete yet. Each `start` is the offset
/// of its first character, and each `base` the element stack length where
/// its elements begin.
enum Frame {
    List {
        start: usize,
        base: usize,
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
    Car(PairHandle),
    Cdr(PairHandle),
    Element(VectorHandle, usize),
}

/// Allocates the objects of a read. Each one's span is recorded, and each
/// slot filled from an [`Item`] that is a hole is registered with the labels.
struct Objects<'a> {
    heap: &'a mut Heap,
    spans: &'a mut SpanTable,
    labels: &'a mut Labels,
}

impl Objects<'_> {
    fn pair(&mut self, car: Item, cdr: Item, span: Range<usize>) -> PairHandle {
        let pair = self.heap.alloc_pair(car.stored_value(), cdr.stored_value());
        self.spans.record(pair, span);
        self.labels.register(car, Location::Car(pair));
        self.labels.register(cdr, Location::Cdr(pair));
        pair
    }

    fn vector(&mut self, elements: &[Datum], span: Range<usize>) -> VectorHandle {
        let values = elements.iter().map(|element| element.item.stored_value());
        let vector = self.heap.alloc_vector(values.collect());
        self.spans.record(vector, span);
        for (index, element) in elements.iter().enumerate() {
            self.labels
                .register(element.item, Location::Element(vector, index));
        }
        vector
    }

    fn string(&mut self, text: String, span: Range<usize>) -> StringHandle {
        let string = self.heap.alloc_string(text);
        self.spans.record(string, span);
        string
    }

    fn bytevector(&mut self, bytes: Vec<u8>, span: Range<usize>) -> BytevectorHandle {
        let bytevector = self.heap.alloc_bytevector(bytes);
        self.spans.record(bytevector, span);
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
    /// `)`.
    Close,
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
    List,
    Vector,
    Bytevector,
    Abbreviation(Symbol),
    /// `#n=`.
    Label(Range<usize>),
    /// `#n#`.
    Reference(Range<usize>),
    Atom(Value),
}

/// A reader of a shared text between two of its datums, which a frame keeps
/// to read the text one datum per round with one reader's buffers.
pub(crate) struct Suspended {
    text: Rc<str>,
    state: State,
}

impl Suspended {
    /// The reader of `text` from its start, as if it began with
    /// `#!fold-case` when `fold_case` is set.
    pub(crate) fn new(text: Rc<str>, fold_case: bool) -> Self {
        Self {
            text,
            state: State {
                fold_case,
                ..State::default()
            },
        }
    }

    /// Reads the next datum of the text, from where the last read stopped,
    /// as [`Reader::read`] does.
    pub(crate) fn read_next(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
    ) -> Result<Option<Value>, ReadError> {
        let mut reader = Reader {
            input: Input::Whole(&self.text),
            state: mem::take(&mut self.state),
        };
        let read = reader.read(heap, symbols);
        self.state = reader.state;
        read
    }

    /// The source ranges of the objects the last datum read allocated.
    pub(crate) fn spans(&self) -> &SpanTable {
        &self.state.spans
    }
}

impl<'src> Reader<'src> {
    pub fn new(source: &'src str) -> Self {
        Self::reading(Input::Whole(source))
    }

    fn reading(input: Input<'src>) -> Self {
        Self {
            input,
            state: State::default(),
        }
    }

    /// The reader of one `read` call on a port: `source` is the port's
    /// unread input, and the reader starts with the port's `fold_case`. It
    /// records no spans, which only compilation reads.
    pub(crate) fn over(source: &'src mut dyn Source, fold_case: bool) -> Self {
        Self {
            input: Input::Stream(source),
            state: State {
                fold_case,
                spans: SpanTable::unrecorded(),
                ..State::default()
            },
        }
    }

    /// The byte offset reading continues from. After a read that failed it
    /// is past the token the error is about, or at the end of the text when
    /// the text ends inside that token.
    pub(crate) fn position(&self) -> usize {
        self.state.position
    }

    /// Whether identifiers and character names are case-folded.
    pub(crate) fn folds_case(&self) -> bool {
        self.state.fold_case
    }

    /// The bytes the scans of this reader have passed, a byte once per scan
    /// that passes it.
    #[cfg(test)]
    pub(crate) fn examined(&self) -> usize {
        self.state.examined.get()
    }

    /// Counts `bytes` as passed by a scan. A no-op outside tests.
    fn examine(&self, bytes: usize) {
        #[cfg(test)]
        self.state.examined.set(self.state.examined.get() + bytes);
        #[cfg(not(test))]
        let _ = bytes;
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
        self.examine(end - from);
        end
    }

    /// This reader, set to read as if its source began with `#!fold-case`.
    pub fn fold_case(mut self) -> Self {
        self.state.fold_case = true;
        self
    }

    /// The source ranges of the objects the last datum read allocated.
    pub fn spans(&self) -> &SpanTable {
        &self.state.spans
    }

    /// The source ranges of the objects the last datum read allocated,
    /// which the reader keeps no more.
    pub(crate) fn take_spans(&mut self) -> SpanTable {
        mem::take(&mut self.state.spans)
    }

    /// Reads the next datum. `Ok(None)` means only intertoken space is left.
    pub fn read(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
    ) -> Result<Option<Value>, ReadError> {
        if let Some(error) = self.state.error {
            return Err(error);
        }
        let result = self.read_datum(heap, symbols);
        if let Err(error) = result {
            self.state.error = Some(error);
        }
        result
    }

    fn read_datum(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
    ) -> Result<Option<Value>, ReadError> {
        loop {
            self.skip_atmosphere()?;
            let start = self.state.position;
            // A top-level datum starts here unless a datum comment does, which
            // is intertoken space and keeps the last datum's spans.
            if self.state.frames.is_empty()
                && self.byte(start).is_some()
                && !self.follows(start, b"#;")
            {
                self.state.spans.clear();
            }
            let Some(token) = self.token(heap, symbols)? else {
                return self
                    .state
                    .frames
                    .last()
                    .map_or(Ok(None), |frame| Err(frame.unfinished()));
            };
            let completed = match token {
                Token::Close => Some(self.close(heap, start)?),
                Token::Dot => {
                    self.dot(start)?;
                    None
                }
                Token::DatumComment => {
                    self.state.frames.push(Frame::DatumComment {
                        start,
                        labels: self.state.labels.entries.len(),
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
                self.state.labels.close_scope(0);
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
            DatumStart::List => Frame::List {
                start,
                base,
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
                entry: self.state.labels.open(&self.input.text()[name], start)?,
            },
            DatumStart::Reference(name) => {
                return Ok(Some(Datum {
                    item: self
                        .state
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
                    let byte = match datum.item.stored_value() {
                        Value::Fixnum(number) => u8::try_from(number).ok(),
                        _ => None,
                    };
                    bytes.push(byte.ok_or(ReadErrorKind::NotAByte.at(datum.span.start))?);
                    return Ok(None);
                }
                Frame::Abbreviation { start, symbol } => {
                    let (start, symbol) = (*start, Value::Symbol(*symbol));
                    self.state.frames.pop();
                    let span = start..datum.span.end;
                    let mut objects = Objects {
                        heap: &mut *heap,
                        spans: &mut self.state.spans,
                        labels: &mut self.state.labels,
                    };
                    let operand =
                        objects.pair(datum.item, Item::Value(Value::EmptyList), datum.span);
                    let outer = objects.pair(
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
                        Item::Hole { entry: target, .. } => self.state.labels.alias(entry, target),
                    }
                    datum.span = start..datum.span.end;
                }
                Frame::DatumComment { labels, .. } => {
                    let labels = *labels;
                    self.state.frames.pop();
                    self.state.labels.close_scope(labels);
                    return Ok(None);
                }
            }
        }
    }

    /// Closes the innermost frame at the `)` at `offset` and builds its
    /// object.
    fn close(&mut self, heap: &mut Heap, offset: usize) -> Result<Datum, ReadError> {
        let frame = self
            .state
            .frames
            .pop()
            .ok_or(ReadErrorKind::UnexpectedClose.at(offset))?;
        let close = offset + 1;
        let mut objects = Objects {
            heap,
            spans: &mut self.state.spans,
            labels: &mut self.state.labels,
        };
        let (start, item) = match frame {
            Frame::List { start, base, end } => {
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
                        let pair = objects.pair(element.item, rest, pair_start..close);
                        Item::Value(Value::Pair(pair))
                    },
                );
                (start, list)
            }
            Frame::Vector { start, base } => {
                let vector = objects.vector(&self.state.elements[base..], start..close);
                self.state.elements.truncate(base);
                (start, Item::Value(Value::Vector(vector)))
            }
            Frame::Bytevector { start, bytes } => {
                let bytevector = objects.bytevector(bytes, start..close);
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
        for location in self.state.labels.define(entry, value) {
            match location {
                Location::Car(pair) => heap.init_car(pair, value),
                Location::Cdr(pair) => heap.init_cdr(pair, value),
                Location::Element(vector, index) => heap.init_vector_set(vector, index, value),
            }
            #[cfg(test)]
            {
                self.state.label_accesses += 1;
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
                    self.examine(1);
                    self.state.position = self.find(self.state.position + 1, |byte| {
                        matches!(byte, b'\n' | b'\r')
                    });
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
        self.state.fold_case = if name.eq_ignore_ascii_case("fold-case") {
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
    fn token(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
    ) -> Result<Option<Token>, ReadError> {
        let start = self.state.position;
        let Some(first) = self.byte(start) else {
            return Ok(None);
        };
        let in_bytevector = matches!(self.state.frames.last(), Some(Frame::Bytevector { .. }));
        let abbreviation = |symbol| Token::Datum(DatumStart::Abbreviation(symbol));
        let (length, token) = match first {
            b')' => (1, Token::Close),
            _ if in_bytevector => return self.byte_token(start).map(Some),
            b'(' => (1, Token::Datum(DatumStart::List)),
            b'\'' => (1, abbreviation(Symbol::QUOTE)),
            b'`' => (1, abbreviation(Symbol::QUASIQUOTE)),
            b',' if self.follows(start + 1, b"@") => (2, abbreviation(Symbol::UNQUOTE_SPLICING)),
            b',' => (1, abbreviation(Symbol::UNQUOTE)),
            b'[' | b']' | b'{' | b'}' => {
                self.state.position = start + 1;
                return Err(ReadErrorKind::ReservedCharacter.at(start));
            }
            b'"' => return self.string_token(heap).map(Some),
            b'|' => return self.symbol_token(symbols).map(Some),
            b'#' => return self.hash_token().map(Some),
            _ => return self.atom_token(symbols).map(Some),
        };
        self.state.position += length;
        Ok(Some(token))
    }

    /// Lexes the token at `start`, directly inside `#u8(` and not `)`.
    fn byte_token(&mut self, start: usize) -> Result<Token, ReadError> {
        if self.follows(start, b"#;") {
            return self.hash_token();
        }
        let atom = self.scan_atom(start);
        number(self.slice(atom), start).unwrap_or(Err(ReadErrorKind::NotAByte.at(start)))
    }

    /// Lexes a string token and allocates the string.
    fn string_token(&mut self, heap: &mut Heap) -> Result<Token, ReadError> {
        let start = self.state.position;
        let text = match self.delimited(b'"')? {
            Delimited::Plain(range) => self.slice(range).to_owned(),
            Delimited::Decoded(text) => text,
        };
        let mut objects = Objects {
            heap,
            spans: &mut self.state.spans,
            labels: &mut self.state.labels,
        };
        let string = objects.string(text, start..self.state.position);
        Ok(Token::Datum(DatumStart::Atom(Value::String(string))))
    }

    /// Lexes a `|...|` identifier.
    fn symbol_token(&mut self, symbols: &mut SymbolTable) -> Result<Token, ReadError> {
        let symbol = match self.delimited(b'|')? {
            Delimited::Plain(range) => self.identifier(symbols, self.slice(range)),
            Delimited::Decoded(name) => self.identifier(symbols, &name),
        };
        Ok(Token::Datum(DatumStart::Atom(Value::Symbol(symbol))))
    }

    /// Reads the text from the `quote` at the reader's position to the next
    /// `quote`, decoding escapes, and continues reading after it. `quote` is
    /// `"` for a string and `|` for an identifier.
    fn delimited(&mut self, quote: u8) -> Result<Delimited, ReadError> {
        let open = self.state.position;
        let content = open + 1;
        let construct = if quote == b'"' {
            Construct::String
        } else {
            Construct::Identifier
        };
        let is_special = |byte: u8| {
            byte == quote || byte == b'\\' || (byte == b'\r' && construct == Construct::String)
        };
        // The text read so far, from the first escape or CR on.
        let mut decoded: Option<String> = None;
        let mut at = content;
        loop {
            let special = self.find(at, is_special);
            let Some(&byte) = self.text().as_bytes().get(special) else {
                self.state.position = special;
                return Err(ReadErrorKind::Unterminated(construct).at(open));
            };
            self.examine(1);
            if let Some(text) = &mut decoded {
                text.push_str(&self.input.text()[at..special]);
            }
            let (piece, next) = match byte {
                byte if byte == quote => {
                    self.state.position = special + 1;
                    return Ok(
                        decoded.map_or(Delimited::Plain(content..special), Delimited::Decoded)
                    );
                }
                b'\\' => match self.decode_escape(special + 1, construct) {
                    Ok(decoded) => decoded,
                    Err(kind) => {
                        self.state.position = self.past_closing_quote(special, quote);
                        let offset = if matches!(kind, ReadErrorKind::Unterminated(_)) {
                            open
                        } else {
                            special
                        };
                        return Err(kind.at(offset));
                    }
                },
                // A CR in a string.
                _ => (Some('\n'), self.skip_lf(special + 1)),
            };
            decoded
                .get_or_insert_with(|| self.input.text()[content..special].to_owned())
                .extend(piece);
            at = next;
        }
    }

    /// Decodes the escape whose first byte after the backslash is at `at`,
    /// and returns the character it stands for, or `None` for a line
    /// continuation, with the offset where the text goes on. Reaching the
    /// end of input inside the escape is `Unterminated(construct)`.
    ///
    /// A `|...|` identifier takes every escape a string does except the line
    /// continuation, which stands for no character. §7.1.1's grammar admits
    /// only the hex escapes, the mnemonic escapes and `\|` there, but §2.1
    /// allows "the same escapes available in strings", and the reader accepts
    /// both.
    fn decode_escape(
        &mut self,
        at: usize,
        construct: Construct,
    ) -> Result<(Option<char>, usize), ReadErrorKind> {
        let unterminated = ReadErrorKind::Unterminated(construct);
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
            b' ' | b'\t' | b'\r' | b'\n' if construct == Construct::String => {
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

    /// The offset just past the `quote` that closes the delimited token
    /// whose text continues at `from`, a backslash or any later offset. A
    /// backslash escapes the byte after it. That is the end of the text when
    /// none closes it.
    fn past_closing_quote(&mut self, from: usize, quote: u8) -> usize {
        let mut at = from;
        loop {
            at = self.find(at, |byte| byte == b'\\' || byte == quote);
            match self.text().as_bytes().get(at).copied() {
                Some(byte) if byte == quote => return at + 1,
                Some(_) if self.reach(at + 2) => at += 2,
                _ => return self.text().len(),
            }
        }
    }

    /// Lexes a token starting with `#`, other than a block comment or a directive.
    fn hash_token(&mut self) -> Result<Token, ReadError> {
        let start = self.state.position;
        let unknown = ReadErrorKind::UnknownHashSyntax.at(start);
        let after = start + 1;
        match self.byte(after).map(|byte| byte.to_ascii_lowercase()) {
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
    fn atom_token(&mut self, symbols: &mut SymbolTable) -> Result<Token, ReadError> {
        let start = self.state.position;
        let atom = self.scan_atom(start);
        let atom = self.slice(atom);
        match classify_atom(atom) {
            Atom::Dot => Ok(Token::Dot),
            Atom::Number(read) => number_token(read, start),
            Atom::Invalid => Err(ReadErrorKind::InvalidIdentifier.at(start)),
            Atom::Identifier => {
                let symbol = self.identifier(symbols, atom);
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
        self.examine(first);
        let end = self.find(start + first, is_delimiter);
        self.state.position = end;
        start..end
    }

    /// The symbol an identifier token names, folded while fold-case is on.
    /// Every identifier token reaches [`SymbolTable::intern`] through here.
    fn identifier(&self, symbols: &mut SymbolTable, name: &str) -> Symbol {
        symbols.intern(&self.folded(name))
    }

    /// `text` as the fold state reads it: case-folded while fold-case is on.
    fn folded<'a>(&self, text: &'a str) -> Cow<'a, str> {
        if self.state.fold_case {
            fold_case(text)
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
    number::read(atom, 10).map(|read| number_token(read, start))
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
    } else if let Some(read) = number::read(atom, 10) {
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

fn is_whitespace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r')
}

/// A delimiter of R7RS §7.1.1. All are ASCII, so a byte equal to one is never
/// part of a multi-byte character.
fn is_delimiter(byte: u8) -> bool {
    is_whitespace(byte) || matches!(byte, b'|' | b'(' | b')' | b'"' | b';')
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

#[cfg(test)]
mod tests;

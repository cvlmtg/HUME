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
use std::collections::hash_map;
use std::fmt;
use std::mem;
use std::ops::Range;
use std::str::Chars;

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

/// What a reader keeps between two datums: where it stopped, and whether it
/// folds case. [`Reader::resume`] continues a text from it, so a caller can
/// hold the text and this and no reader.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Suspended {
    position: usize,
    fold_case: bool,
}

/// Reads the datums of one source text in order.
pub struct Reader<'src> {
    source: &'src str,
    /// The byte offset reading continues from.
    position: usize,
    /// Whether identifiers and character names are case-folded.
    fold_case: bool,
    frames: Vec<Frame<'src>>,
    /// The pending elements of every open list and vector, innermost last.
    elements: Vec<Datum>,
    labels: Labels<'src>,
    /// The openings of the block comments being skipped, innermost last.
    comment_opens: Vec<usize>,
    spans: SpanTable,
    /// The error that stopped the reader.
    error: Option<ReadError>,
    /// How many heap locations resolving labels has read or written.
    #[cfg(test)]
    label_accesses: usize,
}

/// A construct whose datum is not complete yet. Each `start` is the offset
/// of its first character, and each `base` the element stack length where
/// its elements begin.
enum Frame<'src> {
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
    /// Defines the label `name`, whose entry is `entry`, as the next datum.
    Label {
        start: usize,
        name: &'src str,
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

impl Frame<'_> {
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
struct Labels<'src> {
    /// Each open label's name and its entry.
    names: FxHashMap<&'src str, usize>,
    /// The labels in the order they opened.
    entries: Vec<Opened<'src>>,
}

/// A label opened in the datum being read.
struct Opened<'src> {
    /// Its digits, with leading zeros stripped.
    name: &'src str,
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
struct Objects<'a, 'src> {
    heap: &'a mut Heap,
    spans: &'a mut SpanTable,
    labels: &'a mut Labels<'src>,
}

impl Objects<'_, '_> {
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

impl<'src> Labels<'src> {
    /// Opens the label `name`, whose `#` is at `start`, and returns its entry.
    fn open(&mut self, name: &'src str, start: usize) -> Result<usize, ReadError> {
        let entry = self.entries.len();
        match self.names.entry(name) {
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

    /// Makes the label `name`, of entry `entry`, another name for the open
    /// label of entry `target`.
    fn alias(&mut self, name: &'src str, entry: usize, target: usize) {
        let moved = mem::take(self.patches(entry));
        self.patches(target).extend(moved);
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
            self.names.remove(opened.name);
        }
    }
}

enum Token<'src> {
    /// `)`.
    Close,
    /// A lone `.`.
    Dot,
    /// `#;`.
    DatumComment,
    Datum(DatumStart<'src>),
}

/// A token that starts a datum, or is one. A label carries its digits with
/// leading zeros stripped.
enum DatumStart<'src> {
    List,
    Vector,
    Bytevector,
    Abbreviation(Symbol),
    /// `#n=`.
    Label(&'src str),
    /// `#n#`.
    Reference(&'src str),
    Atom(Value),
}

impl<'src> Reader<'src> {
    pub fn new(source: &'src str) -> Self {
        Self {
            source,
            position: 0,
            fold_case: false,
            frames: Vec::new(),
            elements: Vec::new(),
            labels: Labels::default(),
            comment_opens: Vec::new(),
            spans: SpanTable::default(),
            error: None,
            #[cfg(test)]
            label_accesses: 0,
        }
    }

    /// This reader, set to read as if its source began with `#!fold-case`.
    pub fn fold_case(mut self) -> Self {
        self.fold_case = true;
        self
    }

    /// The reader that reads `source` on from where `suspended`, which a
    /// reader of the same text made after a datum, stopped.
    pub(crate) fn resume(source: &'src str, suspended: Suspended) -> Self {
        Self {
            position: suspended.position,
            fold_case: suspended.fold_case,
            ..Self::new(source)
        }
    }

    /// Where this reader stopped. A reader holds no other state between two
    /// datums, so it is called only after one that read whole.
    pub(crate) fn suspend(self) -> Suspended {
        debug_assert!(
            self.frames.is_empty() && self.elements.is_empty() && self.error.is_none(),
            "a reader is suspended between two datums"
        );
        Suspended {
            position: self.position,
            fold_case: self.fold_case,
        }
    }

    /// The source ranges of the objects the last datum read allocated.
    pub fn spans(&self) -> &SpanTable {
        &self.spans
    }

    /// The source ranges of the objects the last datum read allocated,
    /// which the reader keeps no more.
    pub(crate) fn take_spans(&mut self) -> SpanTable {
        mem::take(&mut self.spans)
    }

    /// Reads the next datum. `Ok(None)` means only intertoken space is left.
    pub fn read(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
    ) -> Result<Option<Value>, ReadError> {
        if let Some(error) = self.error {
            return Err(error);
        }
        let result = self.read_datum(heap, symbols);
        if let Err(error) = result {
            self.error = Some(error);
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
            let start = self.position;
            // A top-level datum starts here unless a datum comment does, which
            // is intertoken space and keeps the last datum's spans.
            let rest = &self.source[start..];
            if self.frames.is_empty() && !rest.is_empty() && !rest.starts_with("#;") {
                self.spans.clear();
            }
            let Some(token) = self.token(heap, symbols)? else {
                return self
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
                    self.frames.push(Frame::DatumComment {
                        start,
                        labels: self.labels.entries.len(),
                    });
                    None
                }
                Token::Datum(datum) => self.start_datum(start, datum)?,
            };
            let Some(datum) = completed else {
                continue;
            };
            let value = self.deliver(heap, datum)?;
            if self.frames.is_empty() {
                self.labels.close_scope(0);
            }
            if value.is_some() {
                return Ok(value);
            }
        }
    }

    /// Opens the frame `datum` starts, or returns `datum` when it is a whole
    /// atom or a label reference.
    fn start_datum(
        &mut self,
        start: usize,
        datum: DatumStart<'src>,
    ) -> Result<Option<Datum>, ReadError> {
        if let Some(Frame::List {
            end: ListEnd::Tail(_),
            ..
        }) = self.frames.last()
        {
            return Err(ReadErrorKind::DatumAfterTail.at(start));
        }
        let base = self.elements.len();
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
                name,
                entry: self.labels.open(name, start)?,
            },
            DatumStart::Reference(name) => {
                return Ok(Some(Datum {
                    item: self.labels.reference(name, start)?,
                    span: start..self.position,
                }));
            }
            DatumStart::Atom(value) => {
                return Ok(Some(Datum {
                    item: Item::Value(value),
                    span: start..self.position,
                }));
            }
        };
        self.frames.push(frame);
        Ok(None)
    }

    /// Hands a completed datum to the frames, innermost first, and returns it
    /// once no frame is left to take it.
    fn deliver(&mut self, heap: &mut Heap, mut datum: Datum) -> Result<Option<Value>, ReadError> {
        loop {
            let Some(frame) = self.frames.last_mut() else {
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
                    self.elements.push(datum);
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
                    self.frames.pop();
                    let span = start..datum.span.end;
                    let mut objects = Objects {
                        heap: &mut *heap,
                        spans: &mut self.spans,
                        labels: &mut self.labels,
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
                Frame::Label { start, name, entry } => {
                    let (start, name, entry) = (*start, *name, *entry);
                    self.frames.pop();
                    match datum.item {
                        Item::Value(value) => self.define_label(heap, entry, value),
                        Item::Hole {
                            entry: target,
                            offset,
                        } if target == entry => {
                            return Err(ReadErrorKind::LabelReferencesItself.at(offset));
                        }
                        Item::Hole { entry: target, .. } => self.labels.alias(name, entry, target),
                    }
                    datum.span = start..datum.span.end;
                }
                Frame::DatumComment { labels, .. } => {
                    let labels = *labels;
                    self.frames.pop();
                    self.labels.close_scope(labels);
                    return Ok(None);
                }
            }
        }
    }

    /// Closes the innermost frame at the `)` at `offset` and builds its
    /// object.
    fn close(&mut self, heap: &mut Heap, offset: usize) -> Result<Datum, ReadError> {
        let frame = self
            .frames
            .pop()
            .ok_or(ReadErrorKind::UnexpectedClose.at(offset))?;
        let close = offset + 1;
        let mut objects = Objects {
            heap,
            spans: &mut self.spans,
            labels: &mut self.labels,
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
                let list = self.elements.drain(base..).enumerate().rev().fold(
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
                let vector = objects.vector(&self.elements[base..], start..close);
                self.elements.truncate(base);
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
        for location in self.labels.define(entry, value) {
            match location {
                Location::Car(pair) => heap.set_car(pair, value),
                Location::Cdr(pair) => heap.set_cdr(pair, value),
                Location::Element(vector, index) => heap
                    .vector_set(vector, index, value)
                    .expect("a recorded element is in range"),
            }
            #[cfg(test)]
            {
                self.label_accesses += 1;
            }
        }
    }

    /// Marks the dot at `offset` in the innermost list.
    fn dot(&mut self, offset: usize) -> Result<(), ReadError> {
        match self.frames.last_mut() {
            Some(Frame::List {
                base,
                end: end @ ListEnd::Open,
                ..
            }) if self.elements.len() > *base => {
                *end = ListEnd::AfterDot { dot: offset };
                Ok(())
            }
            _ => Err(ReadErrorKind::UnexpectedDot.at(offset)),
        }
    }

    /// Skips whitespace, line comments, block comments and the fold-case
    /// directives.
    fn skip_atmosphere(&mut self) -> Result<(), ReadError> {
        let bytes = self.source.as_bytes();
        loop {
            match bytes.get(self.position..) {
                Some([byte, ..]) if is_whitespace(*byte) => self.position += 1,
                Some([b';', comment @ ..]) => {
                    let length = comment
                        .iter()
                        .position(|&byte| byte == b'\n' || byte == b'\r')
                        .unwrap_or(comment.len());
                    self.position += 1 + length;
                }
                Some([b'#', b'|', ..]) => self.skip_block_comment()?,
                Some([b'#', b'!', ..]) => self.read_directive()?,
                _ => return Ok(()),
            }
        }
    }

    /// Reads the `#!fold-case` or `#!no-fold-case` directive at the reader's
    /// position and sets the fold state. The name matches ASCII
    /// case-insensitively.
    fn read_directive(&mut self) -> Result<(), ReadError> {
        let start = self.position;
        let name = self.scan_atom(start + 2);
        self.fold_case = if name.eq_ignore_ascii_case("fold-case") {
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
        let bytes = self.source.as_bytes();
        self.comment_opens.push(self.position);
        let mut position = self.position + 2;
        while let Some(&innermost) = self.comment_opens.last() {
            match bytes.get(position..position + 2) {
                Some(b"|#") => {
                    self.comment_opens.pop();
                    position += 2;
                }
                Some(b"#|") => {
                    self.comment_opens.push(position);
                    position += 2;
                }
                Some(_) => {
                    let after = position + 1;
                    position = bytes[after..]
                        .iter()
                        .position(|&byte| matches!(byte, b'|' | b'#'))
                        .map_or(bytes.len(), |skip| after + skip);
                }
                None => {
                    return Err(ReadErrorKind::Unterminated(Construct::BlockComment).at(innermost));
                }
            }
        }
        self.position = position;
        Ok(())
    }

    /// Lexes the token at the reader's position, or `None` at end of input.
    fn token(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
    ) -> Result<Option<Token<'src>>, ReadError> {
        let start = self.position;
        let in_bytevector = matches!(self.frames.last(), Some(Frame::Bytevector { .. }));
        let abbreviation = |symbol| Token::Datum(DatumStart::Abbreviation(symbol));
        let (length, token) = match self.source.as_bytes()[start..] {
            [] => return Ok(None),
            [b')', ..] => (1, Token::Close),
            _ if in_bytevector => return self.byte_token(start).map(Some),
            [b'(', ..] => (1, Token::Datum(DatumStart::List)),
            [b'\'', ..] => (1, abbreviation(Symbol::QUOTE)),
            [b'`', ..] => (1, abbreviation(Symbol::QUASIQUOTE)),
            [b',', b'@', ..] => (2, abbreviation(Symbol::UNQUOTE_SPLICING)),
            [b',', ..] => (1, abbreviation(Symbol::UNQUOTE)),
            [b'[' | b']' | b'{' | b'}', ..] => {
                return Err(ReadErrorKind::ReservedCharacter.at(start));
            }
            [b'"', ..] => return self.string_token(heap).map(Some),
            [b'|', ..] => return self.symbol_token(symbols).map(Some),
            [b'#', ..] => return self.hash_token().map(Some),
            _ => return self.atom_token(symbols).map(Some),
        };
        self.position += length;
        Ok(Some(token))
    }

    /// Lexes the token at `start`, directly inside `#u8(` and not `)`.
    fn byte_token(&mut self, start: usize) -> Result<Token<'src>, ReadError> {
        if self.source[start..].starts_with("#;") {
            return self.hash_token();
        }
        let atom = self.scan_atom(start);
        number(atom, start).unwrap_or(Err(ReadErrorKind::NotAByte.at(start)))
    }

    /// Lexes a string token and allocates the string.
    fn string_token(&mut self, heap: &mut Heap) -> Result<Token<'src>, ReadError> {
        let start = self.position;
        let text = self.delimited(b'"')?.into_owned();
        let mut objects = Objects {
            heap,
            spans: &mut self.spans,
            labels: &mut self.labels,
        };
        let string = objects.string(text, start..self.position);
        Ok(Token::Datum(DatumStart::Atom(Value::String(string))))
    }

    /// Lexes a `|...|` identifier.
    fn symbol_token(&mut self, symbols: &mut SymbolTable) -> Result<Token<'src>, ReadError> {
        let name = self.delimited(b'|')?;
        let symbol = self.identifier(symbols, &name);
        Ok(Token::Datum(DatumStart::Atom(Value::Symbol(symbol))))
    }

    /// Reads the text from the `quote` at the reader's position to the next
    /// `quote`, decoding escapes, and continues reading after it. `quote` is
    /// `"` for a string and `|` for an identifier. Text with no escape and,
    /// in a string, no CR is borrowed from the source.
    fn delimited(&mut self, quote: u8) -> Result<Cow<'src, str>, ReadError> {
        let source = self.source;
        let open = self.position;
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
            let special = source.as_bytes()[at..]
                .iter()
                .position(|&byte| is_special(byte))
                .map(|run| at + run)
                .ok_or(ReadErrorKind::Unterminated(construct).at(open))?;
            if let Some(text) = &mut decoded {
                text.push_str(&source[at..special]);
            }
            let mut rest = source[special + 1..].chars();
            let piece = match source.as_bytes()[special] {
                byte if byte == quote => {
                    self.position = special + 1;
                    return Ok(decoded.map_or(Cow::Borrowed(&source[content..special]), Cow::Owned));
                }
                b'\\' => decode_escape(&mut rest, construct).map_err(|kind| {
                    let offset = if matches!(kind, ReadErrorKind::Unterminated(_)) {
                        open
                    } else {
                        special
                    };
                    kind.at(offset)
                })?,
                // A CR in a string.
                _ => {
                    skip_lf(&mut rest);
                    Some('\n')
                }
            };
            decoded
                .get_or_insert_with(|| source[content..special].to_owned())
                .extend(piece);
            at = source.len() - rest.as_str().len();
        }
    }

    /// Lexes a token starting with `#`, other than a block comment or a directive.
    fn hash_token(&mut self) -> Result<Token<'src>, ReadError> {
        let start = self.position;
        let unknown = ReadErrorKind::UnknownHashSyntax.at(start);
        let after = start + 1;
        match self
            .source
            .as_bytes()
            .get(after)
            .map(u8::to_ascii_lowercase)
        {
            Some(b'(') => {
                self.position = after + 1;
                Ok(Token::Datum(DatumStart::Vector))
            }
            Some(b';') => {
                self.position = after + 1;
                Ok(Token::DatumComment)
            }
            Some(b'\\') => self.character_token(start),
            Some(b'0'..=b'9') => {
                let (digits, rest) = number::split_digits(&self.source[after..]);
                let name = digits.trim_start_matches('0');
                let datum = match rest.as_bytes().first() {
                    Some(b'=') => DatumStart::Label(name),
                    Some(b'#') => DatumStart::Reference(name),
                    _ => return Err(unknown),
                };
                self.position = after + digits.len() + 1;
                Ok(Token::Datum(datum))
            }
            Some(b'u') => {
                let opening = self.source.as_bytes().get(after..after + 3);
                if opening.is_some_and(|opening| opening.eq_ignore_ascii_case(b"u8(")) {
                    self.position = after + 3;
                    Ok(Token::Datum(DatumStart::Bytevector))
                } else {
                    Err(unknown)
                }
            }
            Some(b't' | b'f') => {
                let atom = self.scan_atom(after);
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
                number(atom, start).unwrap_or(Err(unknown))
            }
        }
    }

    /// Lexes the `#\` token at `start`. The first character after it is the
    /// character, even when it is a delimiter.
    fn character_token(&mut self, start: usize) -> Result<Token<'src>, ReadError> {
        let first = start + 2;
        if first >= self.source.len() {
            return Err(ReadErrorKind::UnknownHashSyntax.at(start));
        }
        let token = self.scan_atom(first);
        let mut chars = token.chars();
        let c = match (chars.next(), chars.next()) {
            (Some(c), None) => c,
            _ => named_character(&self.folded(token)).map_err(|kind| kind.at(start))?,
        };
        Ok(Token::Datum(DatumStart::Atom(Value::Char(c))))
    }

    /// Lexes an atom that does not start with `#`.
    fn atom_token(&mut self, symbols: &mut SymbolTable) -> Result<Token<'src>, ReadError> {
        let start = self.position;
        let atom = self.scan_atom(start);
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
    /// taking the first character, and continues reading after it.
    fn scan_atom(&mut self, start: usize) -> &'src str {
        let mut chars = self.source[start..].chars();
        chars.next();
        let rest = chars.as_str();
        let end = self.source.len() - rest.len()
            + rest.bytes().position(is_delimiter).unwrap_or(rest.len());
        self.position = end;
        &self.source[start..end]
    }

    /// The symbol an identifier token names, folded while fold-case is on.
    /// Every identifier token reaches [`SymbolTable::intern`] through here.
    fn identifier(&self, symbols: &mut SymbolTable, name: &str) -> Symbol {
        symbols.intern(&self.folded(name))
    }

    /// `text` as the fold state reads it: case-folded while fold-case is on.
    fn folded<'a>(&self, text: &'a str) -> Cow<'a, str> {
        if self.fold_case {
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

/// Skips the LF that follows a CR, so that a CRLF line ending is one line
/// ending.
fn skip_lf(rest: &mut Chars<'_>) {
    if let Some(after) = rest.as_str().strip_prefix('\n') {
        *rest = after.chars();
    }
}

/// Decodes the escape after a backslash that `rest` now follows, and returns
/// the character it stands for, or `None` for a line continuation. Reaching
/// the end of input inside the escape is `Unterminated(construct)`.
///
/// A `|...|` identifier takes every escape a string does except the line
/// continuation, which stands for no character. §7.1.1's grammar admits only
/// the hex escapes, the mnemonic escapes and `\|` there, but §2.1 allows
/// "the same escapes available in strings", and the reader accepts both.
fn decode_escape(
    rest: &mut Chars<'_>,
    construct: Construct,
) -> Result<Option<char>, ReadErrorKind> {
    let unterminated = ReadErrorKind::Unterminated(construct);
    let c = rest.next().ok_or(unterminated)?;
    if let Some(&(_, decoded)) = MNEMONIC_ESCAPES.iter().find(|&&(letter, _)| letter == c) {
        return Ok(Some(decoded));
    }
    let decoded = match c {
        '|' | '"' | '\\' => c,
        'x' | 'X' => {
            let after_marker = rest.as_str();
            let count = after_marker
                .bytes()
                .take_while(u8::is_ascii_hexdigit)
                .count();
            let (digits, after_digits) = after_marker.split_at(count);
            *rest = after_digits.chars();
            match rest.next() {
                None => return Err(unterminated),
                Some(';') if !digits.is_empty() => scalar_from_hex(digits)?,
                Some(_) => return Err(ReadErrorKind::MalformedHexEscape),
            }
        }
        ' ' | '\t' | '\r' | '\n' if construct == Construct::String => {
            let mut current = c;
            while matches!(current, ' ' | '\t') {
                current = rest.next().ok_or(unterminated)?;
            }
            match current {
                '\n' => {}
                '\r' => skip_lf(rest),
                _ => return Err(ReadErrorKind::UnknownEscape),
            }
            *rest = rest.as_str().trim_start_matches([' ', '\t']).chars();
            return Ok(None);
        }
        _ => return Err(ReadErrorKind::UnknownEscape),
    };
    Ok(Some(decoded))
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
fn number<'src>(atom: &str, start: usize) -> Option<Result<Token<'src>, ReadError>> {
    number::read(atom, 10).map(|read| number_token(read, start))
}

/// The token for a number read from the atom that starts at `start`.
fn number_token<'src>(
    read: Result<Value, ReadErrorKind>,
    start: usize,
) -> Result<Token<'src>, ReadError> {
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

//! The printer: writes a value as text, as R7RS §6.13.3's `display`,
//! `write`, `write-shared` and `write-simple` do.
//!
//! Datum labels are numbered from 0 in the order they appear, and every
//! `#n#` follows its `#n=`: the pass that finds the labelled objects and the
//! pass that writes the text visit the same datums in the same order and
//! skip a labelled object at the same places. A value nested to any depth
//! prints in constant Rust stack.
//!
//! Both passes walk a bounded number of steps at a time, a [`Printing`]
//! keeping where they are between two, so a print whose text has no end,
//! such as `write-simple` of a circular list, or whose text is far longer
//! than its value, stops at a limit or between two rounds of the VM.
//!
//! The printer writes the reader's syntax back with the reader's own tables:
//! its character names, mnemonic escapes and delimiters, and its
//! classification of an atom. It writes numbers with `number_text`, which
//! the reader reads them with.
//!
//! The report leaves the following to the implementation; all four modes
//! share them:
//! - `#t` and `#f`, `#<unspecified>` for the unspecified value and `#<eof>`
//!   for the end-of-file object.
//! - A pair prints in list notation, with one space between elements and
//!   none inside the parentheses. ` . ` comes only before a final cdr that is
//!   not `()`, or before a pair that carries a label, since a label prefixes
//!   a datum: `(a . #0=(b . #0#))`.
//! - A quote form prints as the list it is, `(quote x)`, never as `'x`.
//! - A vector prints as `#(1 2)`, a bytevector as `#u8(0 255)` and a fixnum
//!   in decimal, with a `-` only when it is negative.
//! - A mapping prints as `#<mapping (a . 1) (b . 2)>`: each entry as the
//!   pair of its key and value, in the order of the keys. A hashmap prints
//!   as `#<hashmap (a . 1) (b . 2)>`, in the order of its keys' hashes. A set
//!   prints as `#<set 1 2 3>` and a bag as `#<bag 1 1 2>`, each element once
//!   per occurrence, in hash order.
//! - A comparator prints as `#<comparator>`.
//! - A procedure prints as `#<procedure name>`, with the name a native was
//!   registered under or the variable a `define` bound a closure to, and
//!   as `#<procedure>` when it has no name, as an escape procedure or a
//!   parameter object has none. A record procedure's name is the one its
//!   `define-record-type` gave it.
//! - A record prints as `#<record name>` and a record type as
//!   `#<record-type name>`, with the ⟨name⟩ the type's `define-record-type`
//!   gave it, written raw.
//! - An error object prints as `#<error-object "message">`, with its
//!   message written as `write` writes a string, and as `#<error-object>`
//!   when its message is not a string.
//! - A promise prints as `#<promise>`, whatever its state.
//! - An opaque value prints as the text its type writes for it, such as
//!   `#<pane 1>`.
//!
//! `display` writes strings, characters and symbols raw. The report leaves
//! the rest open: "The display representation of other objects is
//! unspecified. However, display must not loop forever on self-referencing
//! pairs, vectors, or records." Every other object displays as `write`
//! writes it, with `write`'s labels.
//!
//! The report requires `|...|` for a symbol with a non-ASCII name. `write`
//! also writes every name in bars that the reader would not read back, bare,
//! as that symbol; a symbol prints bare only when its name is all ASCII and
//! classifies as an identifier.

mod invisible;
mod labels;
mod walk;

use std::fmt::{self, Write as _};
use std::mem;

use rustc_hash::FxHashMap;

use crate::heap::{Heap, HeapRef};
use crate::number_text::{Digits, Radix, write_flonum};
use crate::reader::{Atom, CHARACTER_NAMES, Delimiter, MNEMONIC_ESCAPES, classify_atom};
use crate::symbol::Symbol;
use crate::value::Value;
use labels::{Labelling, Rule};
use walk::{Container, Leaf, Left, Position, Step, Walk};

/// How [`print()`] writes a value: one mode per R7RS output procedure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrintMode {
    /// `display`: strings, characters and symbols as their raw text,
    /// everything else as `write` writes it.
    Display,
    /// `write`: labels for the objects that form a cycle.
    Write,
    /// `write-shared`: labels for every pair and vector that appears more
    /// than once.
    WriteShared,
    /// `write-simple`: no labels, so a cyclic value prints without end.
    WriteSimple,
}

/// How a leaf prints.
#[derive(Clone, Copy)]
enum Style {
    /// Strings, characters and symbols as their raw text.
    Raw,
    /// As the reader reads it back.
    Written,
}

/// Appends the text of `value` in `mode` to `out`, up to `limit` bytes of
/// it, and says whether it cut the text there, at a character boundary.
/// The work it does follows `limit`, so a value whose text has no end, or
/// is far larger than the value, prints in bounded time. A cut text is
/// the start of the whole text, but it may lack the `#n=` of a label whose
/// first `#n#` would come past the cut.
///
/// Panics if `value` holds a handle from another heap or to a swept object,
/// or a symbol from another table.
///
/// ```
/// use hume_scheme::{Heap, PrintMode, Printed, Reader, Value, print};
///
/// let mut heap = Heap::default();
/// let (pair, _) = Reader::new("(1 . 2)")
///     .read(&mut heap)
///     .expect("the source reads")
///     .expect("the source holds a datum");
/// for mode in [
///     PrintMode::Display,
///     PrintMode::Write,
///     PrintMode::WriteShared,
///     PrintMode::WriteSimple,
/// ] {
///     let mut text = String::new();
///     assert_eq!(print(&heap, pair, mode, &mut text, 100), Printed::Whole);
///     let read = Reader::new(&text)
///         .read(&mut heap)
///         .expect("the text reads");
///     let Some((Value::Pair(read), _)) = read else {
///         panic!("{text} reads back as another kind");
///     };
///     let (Value::Fixnum(1), Value::Fixnum(2)) = (heap.car(read), heap.cdr(read)) else {
///         panic!("{text} reads back as another pair");
///     };
/// }
/// ```
pub fn print(
    heap: &Heap,
    value: Value,
    mode: PrintMode,
    out: &mut String,
    limit: usize,
) -> Printed {
    let start = out.len();
    let mut printing = Printing::new(heap, value, mode);
    // Every step of the text writes a byte but one that goes on along a
    // list or prints an empty leaf, and such a step follows one that wrote:
    // three steps a byte take the text past the limit, so a label pass of
    // that many steps finds the labels of the text before the cut.
    let mut labelling = limit.saturating_mul(3).saturating_add(1);
    loop {
        if let Phase::Labelling(_) = printing.phase {
            if labelling == 0 {
                printing.settle_labels();
            } else {
                labelling = labelling.saturating_sub(PRINT_STEPS);
            }
        }
        let ended = printing.advance(heap, out, PRINT_STEPS);
        if out.len() - start > limit {
            let mut end = start + limit;
            while !out.is_char_boundary(end) {
                end -= 1;
            }
            out.truncate(end);
            return Printed::Cut;
        }
        if ended {
            return Printed::Whole;
        }
    }
}

/// Whether [`print()`] printed the whole text or cut it at its limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Printed {
    Whole,
    Cut,
}

/// The walk steps a round of a print takes at most.
pub(crate) const PRINT_STEPS: usize = 1024;

/// A print in progress: its label pass, then its text, each walked a
/// bounded number of steps at a time, so a print can stop between two of
/// them. Nothing changes the value between two steps of one print.
pub(crate) struct Printing {
    value: Value,
    style: Style,
    phase: Phase,
}

enum Phase {
    Labelling(Labelling),
    Writing { numbering: Numbering, walk: Walk },
}

impl Printing {
    /// The print of `value` in `mode`, its label pass started.
    pub(crate) fn new(heap: &Heap, value: Value, mode: PrintMode) -> Self {
        let (rule, style) = match mode {
            PrintMode::Display => (Some(Rule::Cycles), Style::Raw),
            PrintMode::Write => (Some(Rule::Cycles), Style::Written),
            PrintMode::WriteShared => (Some(Rule::Shared), Style::Written),
            PrintMode::WriteSimple => (None, Style::Written),
        };
        let phase = match rule.and_then(|rule| Labelling::new(heap, value, rule)) {
            Some(labelling) => Phase::Labelling(labelling),
            None => Phase::Writing {
                numbering: Numbering::new(FxHashMap::default()),
                walk: Walk::new(value),
            },
        };
        Self {
            value,
            style,
            phase,
        }
    }

    /// Ends the label pass, if it is on, with the labels it found so far,
    /// and starts the text.
    fn settle_labels(&mut self) {
        if !matches!(self.phase, Phase::Labelling(_)) {
            return;
        }
        let writing = Phase::Writing {
            numbering: Numbering::new(FxHashMap::default()),
            walk: Walk::new(self.value),
        };
        if let Phase::Labelling(labelling) = mem::replace(&mut self.phase, writing)
            && let Phase::Writing { numbering, .. } = &mut self.phase
        {
            numbering.numbers = labelling.labelled();
        }
    }

    /// Takes at most `steps` steps of the label pass and as many of the
    /// text, appending the text they write to `out`, and returns whether
    /// the print has ended.
    pub(crate) fn advance(&mut self, heap: &Heap, out: &mut String, steps: usize) -> bool {
        if let Phase::Labelling(labelling) = &mut self.phase {
            if !labelling.walk(heap, steps) {
                return false;
            }
            self.settle_labels();
        }
        match &mut self.phase {
            Phase::Labelling(_) => unreachable!("the label pass has ended"),
            Phase::Writing { numbering, walk } => {
                for _ in 0..steps {
                    let Some(step) = walk.next(heap) else {
                        return true;
                    };
                    write_step(heap, step, numbering, self.style, out);
                }
                false
            }
        }
    }
}

/// Appends the text of `step` of the print pass.
fn write_step(
    heap: &Heap,
    step: Step<'_>,
    numbering: &mut Numbering,
    style: Style,
    out: &mut String,
) {
    match step {
        Step::Leave(Left::Collection(_) | Left::Box(_)) => out.push('>'),
        Step::Leave(_) => out.push(')'),
        Step::Entry => out.push_str(" ("),
        Step::Leaf(Leaf::EmptyList, Position::Tail) => {}
        Step::Leaf(leaf, position) => {
            separate(position, out);
            leaf_text(heap, leaf, style, out);
        }
        Step::Container(enter, position) => {
            separate(position, out);
            if numbering.opens(enter.container(), out) {
                enter.enter();
            }
        }
        Step::Tail(tail) => {
            let container = Container::Pair(tail.pair());
            if numbering.numbers.contains_key(&HeapRef::from(container)) {
                separate(Position::Tail, out);
                if numbering.opens(container, out) {
                    tail.enter();
                }
            } else {
                tail.continue_list();
            }
        }
    }
}

/// Appends what comes before a datum at `position`.
fn separate(position: Position, out: &mut String) {
    match position {
        Position::First => {}
        Position::Later => out.push(' '),
        Position::Tail => out.push_str(" . "),
    }
}

/// The datum labels a print writes.
struct Numbering {
    /// Each labelled object, with the number its `#n=` got once it is
    /// printed.
    numbers: FxHashMap<HeapRef, Option<usize>>,
    /// The number the next `#n=` gets.
    next: usize,
}

impl Numbering {
    fn new(numbers: FxHashMap<HeapRef, Option<usize>>) -> Self {
        Self { numbers, next: 0 }
    }

    /// Appends the text that opens `container`, and whether the walk enters
    /// it: its `#n=` label and its opening parenthesis, or its `#n#`
    /// reference when its label is printed already.
    fn opens(&mut self, container: Container, out: &mut String) -> bool {
        if let Some(number) = self.numbers.get_mut(&HeapRef::from(container)) {
            match *number {
                Some(printed) => {
                    append(out, format_args!("#{printed}#"));
                    return false;
                }
                None => {
                    *number = Some(self.next);
                    append(out, format_args!("#{}=", self.next));
                    self.next += 1;
                }
            }
        }
        match container {
            Container::Pair(_) => out.push('('),
            Container::Vector(_) => out.push_str("#("),
            Container::Box(_) => out.push_str("#<box"),
            Container::Collection(collection) => {
                out.push_str("#<");
                out.push_str(collection.kind().name());
            }
        }
        true
    }
}

/// Appends `args` to `out`.
fn append(out: &mut String, args: fmt::Arguments<'_>) {
    out.write_fmt(args)
        .expect("writing to a String cannot fail");
}

/// Appends the name of a symbol or a keyword object: as written, bare when
/// it is an ASCII identifier and in bars otherwise.
fn name_text(name: &str, style: Style, out: &mut String) {
    match style {
        Style::Raw => out.push_str(name),
        Style::Written => {
            if name.is_ascii() && matches!(classify_atom(name), Atom::Identifier) {
                out.push_str(name);
            } else {
                delimited(name.chars(), Delimiter::Bar, out);
            }
        }
    }
}

fn leaf_text(heap: &Heap, leaf: Leaf, style: Style, out: &mut String) {
    match leaf {
        Leaf::Fixnum(n) => out.push_str(Digits::of(n, Radix::Decimal).as_str()),
        Leaf::Flonum(x) => write_flonum(x, Radix::Decimal, out),
        Leaf::Char(c) => match style {
            Style::Raw => out.push(c),
            Style::Written => written_char(c, out),
        },
        Leaf::Bool(b) => out.push_str(if b { "#t" } else { "#f" }),
        Leaf::EmptyList => out.push_str("()"),
        Leaf::Unspecified => out.push_str("#<unspecified>"),
        Leaf::Eof => out.push_str("#<eof>"),
        Leaf::Symbol(symbol) => name_text(heap.symbol_name(symbol), style, out),
        Leaf::Keyword(symbol) => {
            out.push_str("#:");
            name_text(heap.symbol_name(symbol), style, out);
        }
        Leaf::String(string) => {
            let text = heap.string(string);
            match style {
                Style::Raw => text.push_to(out),
                Style::Written => delimited(text.chars(), Delimiter::Quote, out),
            }
        }
        Leaf::Bytevector(bytevector) => {
            out.push_str("#u8(");
            for (index, byte) in heap.bytevector(bytevector).iter().enumerate() {
                if index > 0 {
                    out.push(' ');
                }
                out.push_str(Digits::of(i64::from(*byte), Radix::Decimal).as_str());
            }
            out.push(')');
        }
        Leaf::Native(native) => procedure_text(heap, heap.native(native).name(), out),
        Leaf::Closure(closure) => {
            procedure_text(heap, heap.closure(closure).code.compiled().name, out);
        }
        Leaf::Record(record) => {
            let name = heap.record_type_name(heap.record(record).record_type);
            append(out, format_args!("#<record {}>", heap.symbol_name(name)));
        }
        Leaf::RecordType(record_type) => {
            let name = heap.record_type_name(record_type);
            append(
                out,
                format_args!("#<record-type {}>", heap.symbol_name(name)),
            );
        }
        Leaf::Opaque(opaque) => heap.opaque_slot(opaque).write(out),
        Leaf::ErrorObject(error_object) => match heap.error_object(error_object).message {
            Value::String(message) => {
                out.push_str("#<error-object ");
                delimited(heap.string(message).chars(), Delimiter::Quote, out);
                out.push('>');
            }
            _ => out.push_str("#<error-object>"),
        },
        Leaf::Promise => out.push_str("#<promise>"),
        Leaf::Comparator => out.push_str("#<comparator>"),
        Leaf::Environment => out.push_str("#<environment>"),
        Leaf::Port => out.push_str("#<port>"),
    }
}

fn procedure_text(heap: &Heap, name: Option<Symbol>, out: &mut String) {
    match name {
        Some(name) => append(out, format_args!("#<procedure {}>", heap.symbol_name(name))),
        None => out.push_str("#<procedure>"),
    }
}

/// Appends `c` in `#\` notation, which the report requires without choosing
/// among its forms. A character the reader has a name for is written by that
/// name, every other invisible character (see [`invisible`]) as `#\x` and
/// its code point in lowercase hex, and every other character raw.
fn written_char(c: char, out: &mut String) {
    out.push_str("#\\");
    if let Some(&(name, _)) = CHARACTER_NAMES.iter().find(|&&(_, named)| named == c) {
        out.push_str(name);
    } else if invisible::is_invisible(c) {
        append(out, format_args!("x{:x}", u32::from(c)));
    } else {
        out.push(c);
    }
}

/// Appends `text` enclosed in `delimiter`, escaped so the reader reads it
/// back as `text`.
///
/// The report requires a string's `\` and `"` to be escaped, and writes
/// nothing about the other characters. Both forms escape their own
/// delimiter as `\"` or `\|`, the characters with a mnemonic escape (alarm,
/// backspace, tab, linefeed and return) as `\a \b \t \n \r`, every other
/// invisible character (see [`invisible`]) as `\x`, its code point in
/// lowercase hex and `;`, and write every other character raw. A
/// backslash is `\\` in a string and `\x5c;` in a symbol, since §7.1.1's
/// grammar has no `\\` in a symbol. A return is always escaped, since the
/// reader reads a raw one in a string as a linefeed.
fn delimited(text: impl Iterator<Item = char>, delimiter: Delimiter, out: &mut String) {
    let quote = char::from(delimiter.byte());
    out.push(quote);
    for c in text {
        if c == quote {
            out.push('\\');
            out.push(c);
        } else if c == '\\' {
            out.push_str(match delimiter {
                Delimiter::Quote => "\\\\",
                Delimiter::Bar => "\\x5c;",
            });
        } else if invisible::is_invisible(c) {
            match MNEMONIC_ESCAPES.iter().find(|&&(_, escaped)| escaped == c) {
                Some(&(letter, _)) => {
                    out.push('\\');
                    out.push(letter);
                }
                None => append(out, format_args!("\\x{:x};", u32::from(c))),
            }
        } else {
            out.push(c);
        }
    }
    out.push(quote);
}

#[cfg(test)]
mod tests;

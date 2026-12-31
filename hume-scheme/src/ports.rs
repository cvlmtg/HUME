//! Ports (§6.13).
//!
//! A [`Port`] is a textual input port, a binary input port, a textual output
//! port or a binary output port, and each kind holds its buffer and what the
//! buffer comes from or goes to, which is closed once the port is. A port procedure
//! reaches the kind it needs through [`operate`], which raises `not` and the
//! noun phrase of that kind for a port of another kind and `port closed` for
//! a closed one, and every write to a port goes through [`Heap::port_mut`],
//! so the heap's live bytes follow the buffer.
//!
//! An output call that reads the heap, such as `display`, takes the buffer
//! out of the port, appends to it straight from the heap, and puts it back,
//! so it builds no copy of what it writes. `read` takes the whole port out
//! of the heap, and the reader parses its unread text, and refills it,
//! while it allocates in the heap.
//!
//! An output port that writes to a host stream writes through: each output
//! call ends with one `write_all` of what it appended, and the buffer is
//! emptied, keeping a capacity of at most [`BUFFER_SIZE`] bytes.
//!
//! A file output port is buffered: each output call appends to the port's
//! buffer and ends by writing it into a [`BufWriter`] of [`BUFFER_SIZE`]
//! bytes, which writes to the file when it is full, on flush and on close.
//! Sweeping the port or dropping the heap drops the writer, which writes what
//! it holds.
//!
//! An input port holds its unread input in its buffer, and a position in it
//! that every input procedure moves, `read` included, so they share one
//! place in the input. An input operation returns what it read with how many
//! bytes that consumed, and [`Input::consume`] moves the position by them
//! only when the operation succeeded: a call that a fault stops, such as a
//! failed read of the stream, consumes nothing, and the next call starts
//! where it did. A port over a stream gets more input from it when
//! an operation runs out of what is buffered: one `Read::read` of at most
//! [`BUFFER_SIZE`] bytes, of which only whole UTF-8 characters join the
//! text. An operation that scans for its end, such as `read-line`, goes on
//! from where the text ended after a refill, so a scan passes each byte once.
//!
//! A procedure that takes a port as an optional last argument is a
//! [`DefaultingRow`]: the VM supplies the current port where it resolves a
//! call that leaves it out, so the procedure always receives its port.

use std::fs::File;
use std::io::{self, BufWriter, ErrorKind, Read, Write};
use std::mem;
use std::path::{Path, PathBuf};

use crate::builtin::{Builtin, index};
use crate::bytevectors;
use crate::chars::character;
use crate::error::Error;
use crate::heap::{
    BytevectorHandle, Heap, NativeHandle, PortHandle, Spare, StringHandle, Text, Writable,
};
use crate::host::Capability;
use crate::native::{BinaryFn, Carried, NativeCode, PortFn, Ranged2Fn, UnaryFn};
use crate::printer::{PRINT_STEPS, PrintMode, Printing};
use crate::reader::{self, ReadResult, Reader, Source, Stacks};
use crate::sequence::{Bounds, Indexed, range_of};
use crate::symbol::Symbol;
use crate::value::Value;

/// Which way a port's data flows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Direction {
    Input,
    Output,
}

/// What a port carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Content {
    Textual,
    Binary,
}

/// What a port's buffer holds: the text of a textual port, which is UTF-8,
/// or the bytes of a binary one.
trait Buffer: Default {
    fn as_bytes(&self) -> &[u8];

    /// Drops the first `count` bytes, which are all consumed.
    fn drain_front(&mut self, count: usize);

    /// Empties the buffer and keeps its capacity.
    fn clear(&mut self);

    /// Lowers the capacity to `min` bytes, or to the length when that is
    /// more.
    fn shrink_to(&mut self, min: usize);

    /// The bytes of storage the buffer holds.
    fn capacity(&self) -> usize;

    /// Appends what one read of the stream of `feed` put in the first
    /// `filled` bytes of its chunk: the bytes, or the whole characters they
    /// and the carried bytes make.
    fn receive(&mut self, feed: &mut Feed, filled: usize);
}

impl Buffer for String {
    fn as_bytes(&self) -> &[u8] {
        str::as_bytes(self)
    }

    fn drain_front(&mut self, count: usize) {
        drop(self.drain(..count));
    }

    fn clear(&mut self) {
        String::clear(self);
    }

    fn shrink_to(&mut self, min: usize) {
        String::shrink_to(self, min);
    }

    fn capacity(&self) -> usize {
        String::capacity(self)
    }

    fn receive(&mut self, feed: &mut Feed, filled: usize) {
        feed.decode(filled, self);
    }
}

impl Buffer for Vec<u8> {
    fn as_bytes(&self) -> &[u8] {
        self
    }

    fn drain_front(&mut self, count: usize) {
        drop(self.drain(..count));
    }

    fn clear(&mut self) {
        Vec::clear(self);
    }

    fn shrink_to(&mut self, min: usize) {
        Vec::shrink_to(self, min);
    }

    fn capacity(&self) -> usize {
        Vec::capacity(self)
    }

    fn receive(&mut self, feed: &mut Feed, filled: usize) {
        self.extend_from_slice(&feed.chunk[..filled]);
    }
}

/// Where an input port's buffer is refilled from.
enum Supplier {
    /// Nothing: the input ends with the buffer.
    Memory,
    /// No host supplied the stream, so any input raises `no host` of the
    /// capability named.
    Absent(Capability),
    /// A stream.
    Feed(Feed),
    /// Nothing: the port is closed, and its stream, if it had one, dropped.
    Closed,
}

/// What an output port's buffer goes to.
enum Sink {
    /// Nothing: output stays in the buffer, which `get-output-string` and
    /// `get-output-bytevector` read back.
    Memory,
    /// No host supplied the stream, so any output raises `no host` of the
    /// capability named.
    Absent(Capability),
    /// A stream that every output call writes its buffer to.
    Stream(Box<dyn Write>),
    /// A buffered writer over a stream, which every output call writes its
    /// buffer into.
    Buffered(BufWriter<Box<dyn Write>>),
    /// Nothing: the port is closed, and its stream, if it had one, flushed
    /// and dropped.
    Closed(Kept),
}

/// What a closed output port keeps.
#[derive(Clone, Copy)]
enum Kept {
    /// What was written to it, which `get-output-string` and
    /// `get-output-bytevector` read back.
    Output,
    Nothing,
}

impl Sink {
    /// What an output call's buffer is written to: the stream, or the
    /// buffered writer over it. An accumulating port has none, and neither
    /// has a port with no stream.
    fn writer(&mut self) -> Option<&mut dyn Write> {
        match self {
            Self::Stream(stream) => Some(stream),
            Self::Buffered(writer) => Some(writer),
            Self::Memory | Self::Absent(_) | Self::Closed(_) => None,
        }
    }

    /// Flushes the writer, and the stream behind it.
    fn flush(&mut self) -> Result<(), Fault> {
        Ok(self.writer().map_or(Ok(()), |writer| writer.flush())?)
    }
}

/// The capacity in bytes of one read of a stream, and of the buffered writer
/// of a file output port.
const BUFFER_SIZE: usize = 8 * 1024;

/// What a [`Feed`] has found out about its stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Supply {
    /// The stream may deliver more.
    Open,
    /// The stream delivered no more bytes, and no later read asks it.
    Ended,
    /// The stream delivered bytes that are no UTF-8, or ended inside a
    /// character. The text before them was delivered.
    Invalid,
}

/// The stream an input port reads, and what it has read of it that is not
/// yet text.
struct Feed {
    stream: Box<dyn Read>,
    /// Whether a read of the stream may wait for input. A regular file's
    /// never does: it returns data or the end of the file.
    waits: bool,
    /// What a read of the stream fills, after the carried bytes. It is
    /// [`BUFFER_SIZE`] bytes long, and zeroed only when the port is made.
    chunk: Box<[u8]>,
    /// How many bytes at the start of `chunk` begin a character the last
    /// read ended inside. A binary port carries none.
    carried: usize,
    supply: Supply,
}

impl Feed {
    fn new(stream: Box<dyn Read>, waits: bool) -> Self {
        Self {
            stream,
            waits,
            chunk: vec![0; BUFFER_SIZE].into_boxed_slice(),
            carried: 0,
            supply: Supply::Open,
        }
    }

    /// Makes one read of the stream, and appends what it delivers to
    /// `buffer`.
    fn fetch(&mut self, buffer: &mut impl Buffer) -> io::Result<()> {
        let read = loop {
            match self.stream.read(&mut self.chunk[self.carried..]) {
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                result => break result?,
            }
        };
        if read == 0 {
            self.supply = if self.carried == 0 {
                Supply::Ended
            } else {
                Supply::Invalid
            };
            return Ok(());
        }
        let filled = mem::take(&mut self.carried) + read;
        buffer.receive(self, filled);
        Ok(())
    }

    /// Appends the whole characters at the start of the first `filled` bytes
    /// of the chunk to `text`. Bytes that end inside a character move to the
    /// start of the chunk and are carried, and others that are no UTF-8 end
    /// the supply.
    fn decode(&mut self, filled: usize, text: &mut String) {
        let bytes = &self.chunk[..filled];
        let mut checked = 0;
        for piece in bytes.utf8_chunks() {
            text.push_str(piece.valid());
            let invalid = piece.invalid();
            checked += piece.valid().len() + invalid.len();
            if invalid.is_empty() {
                continue;
            }
            let incomplete = checked == filled
                && std::str::from_utf8(invalid).is_err_and(|error| error.error_len().is_none());
            if incomplete {
                self.carried = invalid.len();
                self.chunk.copy_within(filled - self.carried..filled, 0);
            } else {
                self.supply = Supply::Invalid;
            }
            break;
        }
    }
}

/// Why an operation on a port could not go on, before the heap is at hand to
/// build its error.
enum Fault {
    /// The host supplied no stream for the port.
    NoHost(Capability),
    /// The stream failed.
    Stream(io::Error),
    /// The stream delivered bytes that are no UTF-8.
    InvalidUtf8,
}

impl From<io::Error> for Fault {
    fn from(error: io::Error) -> Self {
        Self::Stream(error)
    }
}

/// How many unread bytes an input operation that succeeded read, and, for
/// the tests, how many bytes it passed over to find them.
struct Consumed {
    bytes: usize,
    #[cfg(test)]
    examined: usize,
}

impl Consumed {
    /// `bytes` bytes, each passed over once.
    fn of(bytes: usize) -> Self {
        Self {
            bytes,
            #[cfg(test)]
            examined: bytes,
        }
    }
}

/// A port: what its procedures read or write, and where that goes.
pub(crate) struct Port(Kind);

/// The four kinds of port, each with what only its kind has.
enum Kind {
    TextInput(TextInput),
    BinaryInput(Input<Vec<u8>>),
    TextOutput(Output<String>),
    BinaryOutput(Output<Vec<u8>>),
}

/// An input port over a buffer of `T`.
struct Input<T> {
    buffer: T,
    /// The offset in `buffer` of the first unread byte.
    position: usize,
    supplier: Supplier,
    #[cfg(test)]
    stats: PortStats,
}

/// A textual input port.
struct TextInput {
    input: Input<String>,
    /// Whether `read` folds the case of identifiers, which `#!fold-case`
    /// and `#!no-fold-case` set for the reads that follow.
    fold_case: bool,
    /// The stacks of the reader of the last `read`, once there was one.
    stacks: Option<Box<Stacks>>,
}

/// An output port over a buffer of `T`.
struct Output<T> {
    buffer: T,
    sink: Sink,
}

/// The input a port's operations went through, which tests bound.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct PortStats {
    /// How many bytes the input operations have passed over.
    pub(crate) examined: usize,
}

impl Port {
    /// An open output port of `content` that accumulates what is written.
    fn accumulating(content: Content) -> Self {
        Self(match content {
            Content::Textual => Kind::TextOutput(Output::new(Sink::Memory)),
            Content::Binary => Kind::BinaryOutput(Output::new(Sink::Memory)),
        })
    }

    /// An open textual port of `direction` over a stream no host supplied:
    /// each input or output on it raises `no host` of `capability`.
    fn absent(direction: Direction, capability: Capability) -> Self {
        Self(match direction {
            Direction::Input => Kind::TextInput(TextInput::new(Input::new(
                String::new(),
                Supplier::Absent(capability),
            ))),
            Direction::Output => Kind::TextOutput(Output::new(Sink::Absent(capability))),
        })
    }

    /// An open textual output port that writes through to `stream`.
    fn written_through(stream: Box<dyn Write>) -> Self {
        Self(Kind::TextOutput(Output::new(Sink::Stream(stream))))
    }

    /// An open output port of `content` that buffers what is written, and
    /// writes it to `stream` when the buffer is full, on flush and on close.
    fn buffering(stream: Box<dyn Write>, content: Content) -> Self {
        let sink = Sink::Buffered(BufWriter::with_capacity(BUFFER_SIZE, stream));
        Self(match content {
            Content::Textual => Kind::TextOutput(Output::new(sink)),
            Content::Binary => Kind::BinaryOutput(Output::new(sink)),
        })
    }

    /// An open input port of `content` that reads `stream`, which may wait
    /// for input when `waits` is set.
    fn reading(stream: Box<dyn Read>, content: Content, waits: bool) -> Self {
        Self(match content {
            Content::Textual => Kind::TextInput(TextInput::new(Input::reading(stream, waits))),
            Content::Binary => Kind::BinaryInput(Input::reading(stream, waits)),
        })
    }

    fn direction(&self) -> Direction {
        match &self.0 {
            Kind::TextInput(_) | Kind::BinaryInput(_) => Direction::Input,
            Kind::TextOutput(_) | Kind::BinaryOutput(_) => Direction::Output,
        }
    }

    fn content(&self) -> Content {
        match &self.0 {
            Kind::TextInput(_) | Kind::TextOutput(_) => Content::Textual,
            Kind::BinaryInput(_) | Kind::BinaryOutput(_) => Content::Binary,
        }
    }

    fn is_open(&self) -> bool {
        match &self.0 {
            Kind::TextInput(port) => port.input.is_open(),
            Kind::BinaryInput(port) => port.is_open(),
            Kind::TextOutput(port) => port.is_open(),
            Kind::BinaryOutput(port) => port.is_open(),
        }
    }

    /// The bytes of storage the port's buffers and its reader's stacks hold.
    pub(crate) fn capacity_bytes(&self) -> usize {
        match &self.0 {
            Kind::TextInput(port) => {
                let stacks = port.stacks.as_ref().map_or(0, |stacks| {
                    mem::size_of::<Stacks>() + stacks.capacity_bytes()
                });
                port.input.capacity_bytes() + stacks
            }
            Kind::BinaryInput(port) => port.capacity_bytes(),
            Kind::TextOutput(port) => port.capacity_bytes(),
            Kind::BinaryOutput(port) => port.capacity_bytes(),
        }
    }

    /// Flushes the stream of a stream output port, for the end of an
    /// evaluation, where a failure has nowhere to go. An input port, an
    /// accumulating port and a closed port have no stream to flush.
    pub(crate) fn flush_for_exit(&mut self) {
        let _ = match &mut self.0 {
            Kind::TextOutput(port) => port.sink.flush(),
            Kind::BinaryOutput(port) => port.sink.flush(),
            Kind::TextInput(_) | Kind::BinaryInput(_) => Ok(()),
        };
    }

    /// Closes the port. A stream port flushes, if it writes, and drops its
    /// stream, even when the flush fails. A closed port stays closed.
    fn close(&mut self) -> Result<(), Fault> {
        match &mut self.0 {
            Kind::TextInput(port) => {
                port.input.close();
                Ok(())
            }
            Kind::BinaryInput(port) => {
                port.close();
                Ok(())
            }
            Kind::TextOutput(port) => port.close(),
            Kind::BinaryOutput(port) => port.close(),
        }
    }
}

impl<T: Buffer> Input<T> {
    fn new(buffer: T, supplier: Supplier) -> Self {
        Self {
            buffer,
            position: 0,
            supplier,
            #[cfg(test)]
            stats: PortStats::default(),
        }
    }

    /// An open input port that reads all of `buffer` and no more.
    fn over(buffer: T) -> Self {
        Self::new(buffer, Supplier::Memory)
    }

    /// An open input port that reads `stream`, which may wait for input
    /// when `waits` is set.
    fn reading(stream: Box<dyn Read>, waits: bool) -> Self {
        Self::new(T::default(), Supplier::Feed(Feed::new(stream, waits)))
    }

    /// The bytes of storage the buffer and the chunk of the stream hold.
    fn capacity_bytes(&self) -> usize {
        let chunk = match &self.supplier {
            Supplier::Feed(feed) => feed.chunk.len(),
            Supplier::Memory | Supplier::Absent(_) | Supplier::Closed => 0,
        };
        self.buffer.capacity() + chunk
    }

    fn is_open(&self) -> bool {
        !matches!(self.supplier, Supplier::Closed)
    }

    /// Closes the port, dropping its stream. A closed port stays closed.
    fn close(&mut self) {
        self.supplier = Supplier::Closed;
    }

    /// Raises unless the port, which `value` names, can be read: `port
    /// closed` for a closed port, and `no host` for one over a stream no
    /// host supplied.
    fn readable(&self, value: Value) -> Result<(), Error> {
        match self.supplier {
            Supplier::Closed => Err(Error::port_closed(value)),
            Supplier::Absent(capability) => Err(Error::no_host(capability)),
            Supplier::Memory | Supplier::Feed(_) => Ok(()),
        }
    }

    /// Runs the input operation `operation`, and moves the position past
    /// the bytes it consumed when it succeeds, so a fault consumes nothing.
    fn consume<R>(
        &mut self,
        operation: impl FnOnce(&mut Self) -> Result<(R, Consumed), Fault>,
    ) -> Result<R, Fault> {
        let (result, consumed) = operation(self)?;
        self.position += consumed.bytes;
        #[cfg(test)]
        {
            self.stats.examined += consumed.examined;
        }
        Ok(result)
    }

    /// Gets more input from the stream of the port, after dropping the
    /// input already read. Returns `true` when the unread input grew, and
    /// `false` when the input has ended: a port with no stream to ask, such
    /// as a string port, has. Bytes that are no UTF-8 end the text of a
    /// textual port, and the next refill fails with them. A failed stream is
    /// asked again by the next refill.
    ///
    /// The buffer gives back capacity once it holds over twice what the
    /// unread input and one more read need. Growth leaves at most twice the
    /// length, so the buffer never shrinks while one operation's input grows.
    fn refill(&mut self) -> Result<bool, Fault> {
        let feed = match &mut self.supplier {
            Supplier::Feed(feed) => feed,
            Supplier::Absent(capability) => return Err(Fault::NoHost(*capability)),
            Supplier::Memory | Supplier::Closed => return Ok(false),
        };
        self.buffer.drain_front(mem::take(&mut self.position));
        let before = self.buffer.as_bytes().len();
        if self.buffer.capacity() > 2 * (before + BUFFER_SIZE) {
            self.buffer.shrink_to(before + BUFFER_SIZE);
        }
        loop {
            match feed.supply {
                Supply::Ended => return Ok(false),
                Supply::Invalid => return Err(Fault::InvalidUtf8),
                Supply::Open => {}
            }
            feed.fetch(&mut self.buffer)?;
            if self.buffer.as_bytes().len() > before {
                return Ok(true);
            }
        }
    }

    /// Whether the buffer holds all the input the port will give: it has no
    /// stream, or its stream ended. A refill of such a port adds nothing and
    /// fails nothing.
    fn is_whole(&self) -> bool {
        match &self.supplier {
            Supplier::Memory | Supplier::Closed => true,
            Supplier::Feed(feed) => feed.supply == Supply::Ended,
            Supplier::Absent(_) => false,
        }
    }

    /// Whether the next character or byte, or the end of the input, is there
    /// to be read without waiting: the port holds input, its stream has
    /// ended, or a read of its stream never waits. It asks no stream.
    fn ready(&self) -> bool {
        match &self.supplier {
            Supplier::Feed(feed) => {
                !feed.waits
                    || feed.supply != Supply::Open
                    || self.position < self.buffer.as_bytes().len()
            }
            Supplier::Memory | Supplier::Absent(_) | Supplier::Closed => true,
        }
    }
}

impl Input<String> {
    /// The text the port has not read yet.
    fn unread(&self) -> &str {
        &self.buffer[self.position..]
    }

    /// The next character, which is not read.
    fn peek_char(&mut self) -> Result<Option<char>, Fault> {
        if self.unread().is_empty() && !self.refill()? {
            return Ok(None);
        }
        Ok(self.unread().chars().next())
    }

    /// The next character, which is read.
    fn read_char(&mut self) -> Result<(Option<char>, Consumed), Fault> {
        let c = self.peek_char()?;
        Ok((c, Consumed::of(c.map_or(0, char::len_utf8))))
    }

    /// The next line, or `None` at the end of the input. A line ends at LF,
    /// CR or CR LF, which is read and not part of the line.
    fn take_line(&mut self, spare: &Spare) -> Result<(Option<Text>, Consumed), Fault> {
        let mut source = PortSource {
            input: self,
            failure: None,
        };
        let end = source.find(0, |byte| matches!(byte, b'\n' | b'\r'));
        if let Some(fault) = source.failure {
            return Err(fault);
        }
        // A CR that ends the text may be followed by an LF the stream has yet
        // to deliver. Bytes that are no UTF-8 hold no LF, so the CR before
        // them ends the line, and the next read meets them.
        if source.text().as_bytes()[end..] == *b"\r" {
            source.more();
            match source.failure {
                None | Some(Fault::InvalidUtf8) => {}
                Some(fault) => return Err(fault),
            }
        }
        let unread = self.unread();
        if unread.is_empty() {
            return Ok((None, Consumed::of(0)));
        }
        let ending = match &unread.as_bytes()[end..] {
            [b'\r', b'\n', ..] => 2,
            [_, ..] => 1,
            [] => 0,
        };
        let line = Text::of_str(spare, &unread[..end]);
        Ok((Some(line), Consumed::of(end + ending)))
    }

    /// The next `count` characters, or as many as there are, or `None` when
    /// none are left and `count` is not 0.
    fn take_text(
        &mut self,
        spare: &Spare,
        count: usize,
    ) -> Result<(Option<Text>, Consumed), Fault> {
        // The first `scanned` unread bytes hold `counted` characters.
        let (mut counted, mut scanned) = (0, 0);
        while counted < count {
            for c in self.unread()[scanned..].chars().take(count - counted) {
                counted += 1;
                scanned += c.len_utf8();
            }
            if counted < count && !self.refill()? {
                break;
            }
        }
        if count == 0 {
            return Ok((Some(Text::default()), Consumed::of(0)));
        }
        if scanned == 0 {
            return Ok((None, Consumed::of(0)));
        }
        let taken = Text::of_str(spare, &self.unread()[..scanned]);
        Ok((Some(taken), Consumed::of(scanned)))
    }
}

impl Input<Vec<u8>> {
    /// The bytes the port has not read yet.
    fn unread(&self) -> &[u8] {
        &self.buffer[self.position..]
    }

    /// The next byte, which is not read.
    fn peek_u8(&mut self) -> Result<Option<u8>, Fault> {
        if self.unread().is_empty() && !self.refill()? {
            return Ok(None);
        }
        Ok(self.unread().first().copied())
    }

    /// The next byte, which is read.
    fn read_u8(&mut self) -> Result<(Option<u8>, Consumed), Fault> {
        let byte = self.peek_u8()?;
        Ok((byte, Consumed::of(usize::from(byte.is_some()))))
    }

    /// The next `count` unread bytes, or as many as there are once the
    /// input ends, or `None` when none are left and `count` is not 0.
    fn unread_up_to(&mut self, count: usize) -> Result<Option<&[u8]>, Fault> {
        if count == 0 {
            return Ok(Some(&[]));
        }
        while self.unread().len() < count && self.refill()? {}
        let bytes = self.unread();
        if bytes.is_empty() {
            return Ok(None);
        }
        Ok(Some(&bytes[..count.min(bytes.len())]))
    }

    /// The next `count` bytes, as [`Input::unread_up_to`] gives them, copied.
    fn take_bytes(&mut self, count: usize) -> Result<(Option<Vec<u8>>, Consumed), Fault> {
        let taken = self.unread_up_to(count)?.map(<[u8]>::to_vec);
        let consumed = Consumed::of(taken.as_ref().map_or(0, Vec::len));
        Ok((taken, consumed))
    }

    /// Reads the next bytes, as many as `target` holds or as there are,
    /// into `target`, and returns how many, or `None` when none are left and
    /// `target` is not empty.
    fn read_into(&mut self, target: &mut [u8]) -> Result<(Option<usize>, Consumed), Fault> {
        let read = self.unread_up_to(target.len())?.map(|bytes| {
            target[..bytes.len()].copy_from_slice(bytes);
            bytes.len()
        });
        Ok((read, Consumed::of(read.unwrap_or(0))))
    }
}

impl TextInput {
    fn new(input: Input<String>) -> Self {
        Self {
            input,
            fold_case: false,
            stacks: None,
        }
    }

    /// Takes the whole port out of its heap slot for a reader to parse.
    /// The slot holds an empty placeholder until `read` puts the port back.
    fn take_for_read(&mut self) -> Self {
        let placeholder = Self::new(Input::new(String::new(), Supplier::Closed));
        mem::replace(self, placeholder)
    }
}

impl<T: Buffer> Output<T> {
    fn new(sink: Sink) -> Self {
        Self {
            buffer: T::default(),
            sink,
        }
    }

    /// The bytes of storage the buffer and the buffered writer hold.
    fn capacity_bytes(&self) -> usize {
        let writer = match &self.sink {
            Sink::Buffered(writer) => writer.capacity(),
            Sink::Memory | Sink::Absent(_) | Sink::Stream(_) | Sink::Closed(_) => 0,
        };
        self.buffer.capacity() + writer
    }

    /// Takes the buffer out for an output call to append to, or fails when
    /// the port has no stream to write to.
    fn begin(&mut self) -> Result<T, Fault> {
        if let Sink::Absent(capability) = self.sink {
            return Err(Fault::NoHost(capability));
        }
        Ok(mem::take(&mut self.buffer))
    }

    /// Appends to the buffer with `append`, as a call that reads nothing of
    /// the heap does, between [`Output::begin`] and [`Output::end`].
    fn append(&mut self, append: impl FnOnce(&mut T)) -> Result<(), Fault> {
        let mut buffer = self.begin()?;
        append(&mut buffer);
        self.end(buffer)
    }

    /// Puts back the buffer [`Output::begin`] took, with what the call
    /// appended to it. A stream port writes the buffer to its writer and
    /// empties it, whatever the outcome of the write, keeping at most
    /// [`BUFFER_SIZE`] bytes of its capacity.
    fn end(&mut self, mut buffer: T) -> Result<(), Fault> {
        let written = self.sink.writer().map_or(Ok(()), |writer| {
            let written = writer.write_all(buffer.as_bytes());
            buffer.clear();
            buffer.shrink_to(BUFFER_SIZE);
            written
        });
        self.buffer = buffer;
        Ok(written?)
    }

    fn is_open(&self) -> bool {
        !matches!(self.sink, Sink::Closed(_))
    }

    /// Closes the port. A stream port flushes and drops its stream, even
    /// when the flush fails, and an accumulating port keeps its output. A
    /// closed port stays closed.
    fn close(&mut self) -> Result<(), Fault> {
        let kept = match self.sink {
            Sink::Closed(_) => return Ok(()),
            Sink::Memory => Kept::Output,
            Sink::Absent(_) | Sink::Stream(_) | Sink::Buffered(_) => Kept::Nothing,
        };
        let flushed = self.sink.flush();
        self.sink = Sink::Closed(kept);
        flushed
    }
}

/// A textual input port as a [`Source`]: its unread text, refilled through
/// the port's own [`Input::refill`]. The reader of `read` parses it, and
/// `read-line` scans it.
struct PortSource<'a> {
    input: &'a mut Input<String>,
    /// What stopped a refill. The scan sees the input end there, and the
    /// operation raises the fault whatever the scan found.
    failure: Option<Fault>,
}

impl Source for PortSource<'_> {
    fn text(&self) -> &str {
        self.input.unread()
    }

    fn more(&mut self) -> bool {
        if self.failure.is_some() {
            return false;
        }
        match self.input.refill() {
            Ok(grew) => grew,
            Err(fault) => {
                self.failure = Some(fault);
                false
            }
        }
    }
}

/// What a port predicate tests, or what a procedure that takes a port of
/// either content requires of it. A port of another kind makes a predicate
/// return `#f`, and the procedure raise `not` and the noun phrase of what it
/// wants.
#[derive(Clone, Copy)]
enum Wanted {
    Port,
    Input,
    Output,
    Textual,
    Binary,
}

impl Wanted {
    /// The noun phrase the error names.
    fn name(self) -> &'static str {
        match self {
            Self::Port => "a port",
            Self::Input => "an input port",
            Self::Output => "an output port",
            Self::Textual => "a textual port",
            Self::Binary => "a binary port",
        }
    }

    fn admits(self, port: &Port) -> bool {
        match self {
            Self::Port => true,
            Self::Input => port.direction() == Direction::Input,
            Self::Output => port.direction() == Direction::Output,
            Self::Textual => port.content() == Content::Textual,
            Self::Binary => port.content() == Content::Binary,
        }
    }
}

/// The port `value` is. Raises `not a port` for any other value.
fn handle_of(value: Value) -> Result<PortHandle, Error> {
    match value {
        Value::Port(port) => Ok(port),
        _ => Err(Error::not_port(Wanted::Port.name(), value)),
    }
}

/// The port `value` is, when it is one `wanted` admits. Raises `not a port`
/// for any other value, and the error `wanted` names for a port of another
/// kind.
fn narrow(heap: &Heap, value: Value, wanted: Wanted) -> Result<PortHandle, Error> {
    let port = handle_of(value)?;
    if wanted.admits(heap.port(port)) {
        Ok(port)
    } else {
        Err(Error::not_port(wanted.name(), value))
    }
}

/// Raises `not a port` unless `value` is a port, open or closed.
pub(crate) fn check_port(value: Value) -> Result<(), Error> {
    handle_of(value).map(|_| ())
}

/// The textual input port `port` is, when it is one that can be read.
/// Raises `not a textual input port` about `value`, which names `port`, or
/// what [`Input::readable`] raises.
fn text_input(port: &mut Port, value: Value) -> Result<&mut TextInput, Error> {
    match &mut port.0 {
        Kind::TextInput(port) => port.input.readable(value).map(|()| port),
        Kind::BinaryInput(_) | Kind::TextOutput(_) | Kind::BinaryOutput(_) => {
            Err(Error::not_port("a textual input port", value))
        }
    }
}

/// As [`text_input`] for a binary input port.
fn binary_input(port: &mut Port, value: Value) -> Result<&mut Input<Vec<u8>>, Error> {
    match &mut port.0 {
        Kind::BinaryInput(port) => port.readable(value).map(|()| port),
        Kind::TextInput(_) | Kind::TextOutput(_) | Kind::BinaryOutput(_) => {
            Err(Error::not_port("a binary input port", value))
        }
    }
}

/// As [`text_input`] for an open textual output port.
fn text_output(port: &mut Port, value: Value) -> Result<&mut Output<String>, Error> {
    match &mut port.0 {
        Kind::TextOutput(port) if port.is_open() => Ok(port),
        Kind::TextOutput(_) => Err(Error::port_closed(value)),
        Kind::TextInput(_) | Kind::BinaryInput(_) | Kind::BinaryOutput(_) => {
            Err(Error::not_port("a textual output port", value))
        }
    }
}

/// As [`text_input`] for an open binary output port.
fn binary_output(port: &mut Port, value: Value) -> Result<&mut Output<Vec<u8>>, Error> {
    match &mut port.0 {
        Kind::BinaryOutput(port) if port.is_open() => Ok(port),
        Kind::BinaryOutput(_) => Err(Error::port_closed(value)),
        Kind::TextInput(_) | Kind::BinaryInput(_) | Kind::TextOutput(_) => {
            Err(Error::not_port("a binary output port", value))
        }
    }
}

/// As [`text_input`] for the sink of an open output port of either content.
fn output_sink(port: &mut Port, value: Value) -> Result<&mut Sink, Error> {
    match &mut port.0 {
        Kind::TextOutput(Output { sink, .. }) | Kind::BinaryOutput(Output { sink, .. })
            if !matches!(sink, Sink::Closed(_)) =>
        {
            Ok(sink)
        }
        Kind::TextOutput(_) | Kind::BinaryOutput(_) => Err(Error::port_closed(value)),
        Kind::TextInput(_) | Kind::BinaryInput(_) => {
            Err(Error::not_port(Wanted::Output.name(), value))
        }
    }
}

/// A new string of the text of `error`, for the reason an error reports.
fn reason(heap: &mut Heap, error: &io::Error) -> Value {
    Value::String(heap.alloc_string(error.to_string()))
}

/// The error `fault` raises for `port`.
fn raise(heap: &mut Heap, port: PortHandle, fault: Fault) -> Error {
    match fault {
        Fault::NoHost(capability) => Error::no_host(capability),
        Fault::Stream(error) => {
            let reason = reason(heap, &error);
            Error::stream_failed(Value::Port(port), reason)
        }
        Fault::InvalidUtf8 => Error::invalid_utf8(Value::Port(port)),
    }
}

/// Runs `operation` on what `access` reaches of the port `value`, and raises
/// the error of the fault it ends in. Raises `not a port` for a value that
/// is no port, and what `access` raises for a port it does not reach.
fn operate<P: ?Sized, R>(
    heap: &mut Heap,
    value: Value,
    access: impl FnOnce(&mut Port, Value) -> Result<&mut P, Error>,
    operation: impl FnOnce(&mut P) -> Result<R, Fault>,
) -> Result<R, Error> {
    operate_with_spare(heap, value, access, |reached, _| operation(reached))
}

/// As [`operate`], with the heap's spare storage for a string `operation`
/// builds out of what the port holds.
fn operate_with_spare<P: ?Sized, R>(
    heap: &mut Heap,
    value: Value,
    access: impl FnOnce(&mut Port, Value) -> Result<&mut P, Error>,
    operation: impl FnOnce(&mut P, &Spare) -> Result<R, Fault>,
) -> Result<R, Error> {
    let port = handle_of(value)?;
    heap.port_mut_with_spare(port, |slot, spare| {
        access(slot, value).map(|reached| operation(reached, spare))
    })?
    .map_err(|fault| raise(heap, port, fault))
}

/// As [`operate`], with the bytes of `bytevector` for `operation` to read
/// the port's input into.
fn operate_with_bytes<P: ?Sized, R>(
    heap: &mut Heap,
    value: Value,
    bytevector: Writable<BytevectorHandle>,
    access: impl FnOnce(&mut Port, Value) -> Result<&mut P, Error>,
    operation: impl FnOnce(&mut P, &mut [u8]) -> Result<R, Fault>,
) -> Result<R, Error> {
    let port = handle_of(value)?;
    heap.port_mut_with_bytes(port, bytevector, |slot, bytes| {
        access(slot, value).map(|reached| operation(reached, bytes))
    })?
    .map_err(|fault| raise(heap, port, fault))
}

/// Closes `port`. A closed port stays closed, and closing one again has no
/// effect. What an accumulating port holds is kept, and a stream port
/// flushes its stream and releases it.
pub(crate) fn close(heap: &mut Heap, port: PortHandle) -> Result<(), Error> {
    heap.port_mut(port, Port::close)
        .map_err(|fault| raise(heap, port, fault))
}

/// Appends to the buffer of the port `value`, an open output port that
/// `access` reaches, with `append`, which reads the heap, and ends the call.
fn output<T: Buffer, A>(
    heap: &mut Heap,
    value: Value,
    access: A,
    append: impl FnOnce(&Heap, &mut T),
) -> Result<Value, Error>
where
    A: Fn(&mut Port, Value) -> Result<&mut Output<T>, Error> + Copy,
{
    let mut buffer = operate(heap, value, access, Output::begin)?;
    append(heap, &mut buffer);
    operate(heap, value, access, |port| port.end(buffer))?;
    Ok(Value::Unspecified)
}

/// Appends to the buffer of the port `value`, an open output port that
/// `access` reaches, with `append`, which reads nothing of the heap, and
/// ends the call, in one access to the port.
fn appended<T: Buffer>(
    heap: &mut Heap,
    value: Value,
    access: impl FnOnce(&mut Port, Value) -> Result<&mut Output<T>, Error>,
    append: impl FnOnce(&mut T),
) -> Result<Value, Error> {
    operate(heap, value, access, |output| output.append(append))?;
    Ok(Value::Unspecified)
}

/// Whether `value` is a port that `wanted` admits, for the predicates that
/// take any object.
fn tells(heap: &Heap, value: Value, wanted: Wanted) -> Result<Value, Error> {
    Ok(Value::Bool(
        matches!(value, Value::Port(port) if wanted.admits(heap.port(port))),
    ))
}

/// `input-port-open?` and `output-port-open?`: whether the port is open and
/// flows `direction`.
fn is_open(heap: &Heap, argument: Value, direction: Direction) -> Result<Value, Error> {
    let port = heap.port(handle_of(argument)?);
    Ok(Value::Bool(port.is_open() && port.direction() == direction))
}

/// `close-port`, `close-input-port` and `close-output-port`: closes the
/// port `argument` names, which must be one `wanted` admits.
fn close_wanted(heap: &mut Heap, argument: Value, wanted: Wanted) -> Result<Value, Error> {
    let port = narrow(heap, argument, wanted)?;
    close(heap, port)?;
    Ok(Value::Unspecified)
}

fn close_port(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    close_wanted(heap, a, Wanted::Port)
}

fn open_output_string(heap: &mut Heap) -> Result<Value, Error> {
    Ok(Value::Port(
        heap.alloc_port(Port::accumulating(Content::Textual)),
    ))
}

fn open_output_bytevector(heap: &mut Heap) -> Result<Value, Error> {
    Ok(Value::Port(
        heap.alloc_port(Port::accumulating(Content::Binary)),
    ))
}

/// §6.13.1: `get-output-string` "returns a string consisting of the
/// characters that have been output to the port so far in the order they
/// were output", a new string each time, also after the port is closed.
fn get_output_string(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    let Port(Kind::TextOutput(Output {
        buffer,
        sink: Sink::Memory | Sink::Closed(Kept::Output),
    })) = heap.port(handle_of(a)?)
    else {
        return Err(Error::not_port("a string output port", a));
    };
    let text = Text::of_str(heap.spare(), buffer);
    Ok(Value::String(heap.alloc_text(text)))
}

/// `get-output-bytevector`, as [`get_output_string`] for the bytes.
fn get_output_bytevector(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    let Port(Kind::BinaryOutput(Output {
        buffer,
        sink: Sink::Memory | Sink::Closed(Kept::Output),
    })) = heap.port(handle_of(a)?)
    else {
        return Err(Error::not_port("a bytevector output port", a));
    };
    let bytes = buffer.clone();
    Ok(Value::Bytevector(heap.alloc_bytevector(bytes)))
}

/// `open-input-string`: a textual input port over a copy of the string's
/// text, so changing the string afterwards does not change what is read.
fn open_input_string(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    let string = StringHandle::narrow(a)?;
    let text = heap.string(string).to_str().into_owned();
    let port = Port(Kind::TextInput(TextInput::new(Input::over(text))));
    Ok(Value::Port(heap.alloc_port(port)))
}

/// `open-input-bytevector`, as [`open_input_string`] for the bytes.
fn open_input_bytevector(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    let bytevector = BytevectorHandle::narrow(a)?;
    let bytes = heap.bytevector(bytevector).to_vec();
    Ok(Value::Port(
        heap.alloc_port(Port(Kind::BinaryInput(Input::over(bytes)))),
    ))
}

/// The path of the file the string `filename` names, as the OS resolves the
/// name. Raises when `filename` is no string.
fn file_path(heap: &Heap, filename: Value) -> Result<PathBuf, Error> {
    let name = StringHandle::narrow(filename)?;
    Ok(PathBuf::from(&*heap.string(name).to_str()))
}

/// Opens the file at `path` for reading, as a port of `content` that may wait
/// for input unless the file is a regular one. A directory cannot be opened.
fn open_input(path: &Path, content: Content) -> io::Result<Port> {
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    if metadata.is_dir() {
        return Err(ErrorKind::IsADirectory.into());
    }
    Ok(Port::reading(Box::new(file), content, !metadata.is_file()))
}

/// The one open of a file: a port of `direction` and `content` over the file
/// `filename` names. An output port creates the file or truncates it, when
/// the host lets it.
pub(crate) fn open_file(
    heap: &mut Heap,
    filename: Value,
    direction: Direction,
    content: Content,
) -> Result<Value, Error> {
    let path = file_path(heap, filename)?;
    let opened = match direction {
        Direction::Input => open_input(&path, content),
        Direction::Output => {
            let permit = heap
                .permit_file_change()
                .map_err(|refusal| Error::open_failed(filename, refusal))?;
            permit
                .create(&path)
                .map(|file| Port::buffering(Box::new(file), content))
        }
    };
    let port = opened.map_err(|error| Error::open_failed(filename, reason(heap, &error)))?;
    Ok(Value::Port(heap.alloc_port(port)))
}

fn file_exists(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    Ok(Value::Bool(file_path(heap, a)?.exists()))
}

fn delete_file(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    let path = file_path(heap, a)?;
    let permit = heap
        .permit_file_change()
        .map_err(|refusal| Error::delete_failed(a, refusal))?;
    permit
        .delete(&path)
        .map_err(|error| Error::delete_failed(a, reason(heap, &error)))?;
    Ok(Value::Unspecified)
}

fn eof_object(_: &mut Heap) -> Result<Value, Error> {
    Ok(Value::Eof)
}

fn is_eof_object(_: &mut Heap, a: Value) -> Result<Value, Error> {
    Ok(Value::Bool(matches!(a, Value::Eof)))
}

/// `read port`: the next datum of the port's unread text, and the port left
/// just past it. The port is out of the heap while the reader runs, and is
/// put back past what the reader read, a datum or the text a read error is
/// about, or where it was when a fault stopped the reader.
fn read(heap: &mut Heap, port: Value) -> Result<Value, Error> {
    let handle = handle_of(port)?;
    let mut port = operate(heap, port, text_input, |port| Ok(port.take_for_read()))?;
    let fold_case = port.fold_case;
    let outcome = port.input.consume(|input| {
        let stacks = port.stacks.get_or_insert_default();
        if input.is_whole() {
            let text = reader::Input::Whole(input.unread());
            return Ok(read_datum(text, fold_case, stacks, heap));
        }
        let mut source = PortSource {
            input,
            failure: None,
        };
        let stream = reader::Input::Stream(&mut source);
        let read = read_datum(stream, fold_case, stacks, heap);
        match source.failure {
            Some(fault) => Err(fault),
            None => Ok(read),
        }
    });
    let outcome = outcome.map(|(result, folds_case)| {
        port.fold_case = folds_case;
        result
    });
    heap.port_mut(handle, |slot| *slot = Port(Kind::TextInput(port)));
    match outcome.map_err(|fault| raise(heap, handle, fault))? {
        Ok(read) => Ok(read.map_or(Value::Eof, |(datum, _)| datum)),
        Err(error) => Err(Error::read_error(error)),
    }
}

/// The next datum of `input`, read with the port's `fold_case` and its
/// `stacks`, which get the reader's back: the read, and whether the reader
/// folds case after it, with the input it consumed.
fn read_datum(
    input: reader::Input<'_>,
    fold_case: bool,
    stacks: &mut Stacks,
    heap: &mut Heap,
) -> ((ReadResult, bool), Consumed) {
    let mut reader = Reader::over(input, fold_case, mem::take(stacks));
    let result = reader.read(heap);
    let consumed = Consumed {
        bytes: reader.position(),
        #[cfg(test)]
        examined: reader.stats().examined,
    };
    let folds_case = reader.folds_case();
    *stacks = reader.into_stacks();
    ((result, folds_case), consumed)
}

fn read_char(heap: &mut Heap, port: Value) -> Result<Value, Error> {
    let c = operate(heap, port, text_input, |port| {
        port.input.consume(Input::read_char)
    })?;
    Ok(c.map_or(Value::Eof, Value::Char))
}

fn peek_char(heap: &mut Heap, port: Value) -> Result<Value, Error> {
    let c = operate(heap, port, text_input, |port| port.input.peek_char())?;
    Ok(c.map_or(Value::Eof, Value::Char))
}

fn read_u8(heap: &mut Heap, port: Value) -> Result<Value, Error> {
    let byte = operate(heap, port, binary_input, |input| {
        input.consume(Input::read_u8)
    })?;
    Ok(byte.map_or(Value::Eof, |byte| Value::Fixnum(i64::from(byte))))
}

fn peek_u8(heap: &mut Heap, port: Value) -> Result<Value, Error> {
    let byte = operate(heap, port, binary_input, Input::peek_u8)?;
    Ok(byte.map_or(Value::Eof, |byte| Value::Fixnum(i64::from(byte))))
}

fn char_ready(heap: &mut Heap, port: Value) -> Result<Value, Error> {
    operate(heap, port, text_input, |port| Ok(port.input.ready())).map(Value::Bool)
}

fn u8_ready(heap: &mut Heap, port: Value) -> Result<Value, Error> {
    operate(heap, port, binary_input, |input| Ok(input.ready())).map(Value::Bool)
}

fn read_line(heap: &mut Heap, port: Value) -> Result<Value, Error> {
    let line = operate_with_spare(heap, port, text_input, |port, spare| {
        port.input.consume(|input| input.take_line(spare))
    })?;
    Ok(line.map_or(Value::Eof, |line| Value::String(heap.alloc_text(line))))
}

/// `read-string k port`.
fn read_string(heap: &mut Heap, count: Value, port: Value) -> Result<Value, Error> {
    let count = index(count)?;
    let text = operate_with_spare(heap, port, text_input, |port, spare| {
        port.input.consume(|input| input.take_text(spare, count))
    })?;
    Ok(text.map_or(Value::Eof, |text| Value::String(heap.alloc_text(text))))
}

/// `read-bytevector k port`.
fn read_bytevector(heap: &mut Heap, count: Value, port: Value) -> Result<Value, Error> {
    let count = index(count)?;
    let bytes = operate(heap, port, binary_input, |input| {
        input.consume(|input| input.take_bytes(count))
    })?;
    Ok(bytes.map_or(Value::Eof, |bytes| {
        Value::Bytevector(heap.alloc_bytevector(bytes))
    }))
}

/// `read-bytevector! bytevector port [start [end]]`: reads into the range,
/// and returns the count of bytes read. The bytevector and its range are
/// checked first, then the port, then that the bytevector is writable, all
/// before any input is read.
fn read_bytevector_into(
    heap: &mut Heap,
    target: Value,
    port: Value,
    bounds: Bounds,
) -> Result<Value, Error> {
    let (bytevector, range) = range_of::<BytevectorHandle>(heap, target, bounds)?;
    operate(heap, port, binary_input, |_| Ok(()))?;
    let bytevector = heap.writable(bytevector)?;
    let read = operate_with_bytes(heap, port, bytevector, binary_input, |input, bytes| {
        input.consume(|input| input.read_into(&mut bytes[range]))
    })?;
    Ok(read.map_or(Value::Eof, Value::count))
}

/// Writes the next round of `printing` to the port `port`, an open textual
/// output port, and returns whether the print has ended.
pub(crate) fn print_round(
    heap: &mut Heap,
    port: Value,
    printing: &mut Printing,
) -> Result<bool, Error> {
    let mut ended = false;
    output(heap, port, text_output, |heap, text| {
        ended = printing.advance(heap, text, PRINT_STEPS);
    })?;
    Ok(ended)
}

fn newline(heap: &mut Heap, port: Value) -> Result<Value, Error> {
    appended(heap, port, text_output, |text| text.push('\n'))
}

fn write_char(heap: &mut Heap, c: Value, port: Value) -> Result<Value, Error> {
    let c = character(c)?;
    appended(heap, port, text_output, |text| text.push(c))
}

fn write_u8(heap: &mut Heap, byte: Value, port: Value) -> Result<Value, Error> {
    let byte = bytevectors::byte(byte)?;
    appended(heap, port, binary_output, |bytes| bytes.push(byte))
}

/// `write-string string port [start [end]]`: the characters of the range.
fn write_string(
    heap: &mut Heap,
    string: Value,
    port: Value,
    bounds: Bounds,
) -> Result<Value, Error> {
    let (string, range) = range_of::<StringHandle>(heap, string, bounds)?;
    output(heap, port, text_output, |heap, text| {
        heap.string(string).slice(range).push_to(text);
    })
}

/// `write-bytevector bytevector port [start [end]]`: the bytes of the range.
fn write_bytevector(
    heap: &mut Heap,
    bytevector: Value,
    port: Value,
    bounds: Bounds,
) -> Result<Value, Error> {
    let (bytevector, range) = range_of::<BytevectorHandle>(heap, bytevector, bounds)?;
    output(heap, port, binary_output, |heap, bytes| {
        bytes.extend_from_slice(&heap.bytevector(bytevector)[range]);
    })
}

/// `flush-output-port`. Output reaches an accumulating port's buffer as it
/// is written, so only a stream port has anything to flush.
fn flush_output_port(heap: &mut Heap, port: Value) -> Result<Value, Error> {
    operate(heap, port, output_sink, Sink::flush)?;
    Ok(Value::Unspecified)
}

/// The port procedures that never default a port, each under its report
/// name.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::unary("port?", |heap, a| tells(heap, a, Wanted::Port)),
    Builtin::unary("input-port?", |heap, a| tells(heap, a, Wanted::Input)),
    Builtin::unary("output-port?", |heap, a| tells(heap, a, Wanted::Output)),
    Builtin::unary("textual-port?", |heap, a| tells(heap, a, Wanted::Textual)),
    Builtin::unary("binary-port?", |heap, a| tells(heap, a, Wanted::Binary)),
    Builtin::unary("input-port-open?", |heap, a| {
        is_open(heap, a, Direction::Input)
    }),
    Builtin::unary("output-port-open?", |heap, a| {
        is_open(heap, a, Direction::Output)
    }),
    Builtin::unary("close-port", close_port),
    Builtin::unary("close-input-port", |heap, a| {
        close_wanted(heap, a, Wanted::Input)
    }),
    Builtin::unary("close-output-port", |heap, a| {
        close_wanted(heap, a, Wanted::Output)
    }),
    Builtin::nullary("open-output-string", open_output_string),
    Builtin::unary("get-output-string", get_output_string),
    Builtin::nullary("open-output-bytevector", open_output_bytevector),
    Builtin::unary("get-output-bytevector", get_output_bytevector),
    Builtin::unary("open-input-string", open_input_string),
    Builtin::unary("open-input-bytevector", open_input_bytevector),
    Builtin::unary("open-input-file", |heap, a| {
        open_file(heap, a, Direction::Input, Content::Textual)
    }),
    Builtin::unary("open-binary-input-file", |heap, a| {
        open_file(heap, a, Direction::Input, Content::Binary)
    }),
    Builtin::unary("open-output-file", |heap, a| {
        open_file(heap, a, Direction::Output, Content::Textual)
    }),
    Builtin::unary("open-binary-output-file", |heap, a| {
        open_file(heap, a, Direction::Output, Content::Binary)
    }),
    Builtin::unary("file-exists?", file_exists),
    Builtin::unary("delete-file", delete_file),
    Builtin::nullary("eof-object", eof_object),
    Builtin::unary("eof-object?", is_eof_object),
];

/// A builtin whose function takes a port, which is the current port of
/// `direction` when a call leaves it out.
struct DefaultingRow {
    name: &'static str,
    function: PortFn,
    direction: Direction,
}

impl DefaultingRow {
    /// A builtin whose only argument is its port.
    const fn only_port(name: &'static str, function: UnaryFn, direction: Direction) -> Self {
        Self {
            name,
            function: PortFn::Port(function),
            direction,
        }
    }

    /// A builtin whose argument 0 is what it writes, or the count it reads,
    /// and whose argument 1 is its port.
    const fn after_operand(name: &'static str, function: BinaryFn, direction: Direction) -> Self {
        Self {
            name,
            function: PortFn::OperandPort(function),
            direction,
        }
    }

    /// A builtin that prints its argument 0 in `mode` to its port, its
    /// argument 1.
    const fn printing(name: &'static str, mode: PrintMode) -> Self {
        Self {
            name,
            function: PortFn::Print(mode),
            direction: Direction::Output,
        }
    }

    /// A builtin whose argument 0 is what it writes, or the bytevector it
    /// reads into, whose argument 1 is its port, and whose `start` and `end`
    /// of a range of argument 0 may follow.
    const fn after_operand_ranged(
        name: &'static str,
        function: Ranged2Fn,
        direction: Direction,
    ) -> Self {
        Self {
            name,
            function: PortFn::OperandPortRanged(function),
            direction,
        }
    }
}

/// The procedures that default their port.
const DEFAULTING: &[DefaultingRow] = &[
    DefaultingRow::only_port("newline", newline, Direction::Output),
    DefaultingRow::only_port("flush-output-port", flush_output_port, Direction::Output),
    DefaultingRow::printing("write", PrintMode::Write),
    DefaultingRow::printing("write-shared", PrintMode::WriteShared),
    DefaultingRow::printing("write-simple", PrintMode::WriteSimple),
    DefaultingRow::printing("display", PrintMode::Display),
    DefaultingRow::after_operand("write-char", write_char, Direction::Output),
    DefaultingRow::after_operand("write-u8", write_u8, Direction::Output),
    DefaultingRow::after_operand_ranged("write-string", write_string, Direction::Output),
    DefaultingRow::after_operand_ranged("write-bytevector", write_bytevector, Direction::Output),
    DefaultingRow::only_port("read", read, Direction::Input),
    DefaultingRow::only_port("read-char", read_char, Direction::Input),
    DefaultingRow::only_port("peek-char", peek_char, Direction::Input),
    DefaultingRow::only_port("read-line", read_line, Direction::Input),
    DefaultingRow::only_port("char-ready?", char_ready, Direction::Input),
    DefaultingRow::only_port("read-u8", read_u8, Direction::Input),
    DefaultingRow::only_port("peek-u8", peek_u8, Direction::Input),
    DefaultingRow::only_port("u8-ready?", u8_ready, Direction::Input),
    DefaultingRow::after_operand("read-string", read_string, Direction::Input),
    DefaultingRow::after_operand("read-bytevector", read_bytevector, Direction::Input),
    DefaultingRow::after_operand_ranged("read-bytevector!", read_bytevector_into, Direction::Input),
];

/// The procedures that call a procedure with a current port bound to the
/// port of a file they open, each with its name and the direction of the
/// port.
const BINDING: &[(&str, Direction)] = &[
    ("with-input-from-file", Direction::Input),
    ("with-output-to-file", Direction::Output),
];

/// The streams a host supplies behind the initial current ports.
pub(crate) struct Streams {
    pub(crate) input: Box<dyn Read>,
    pub(crate) output: Box<dyn Write>,
    pub(crate) error: Box<dyn Write>,
}

/// Allocates the three current-port parameter objects, each over its stream
/// in `streams`, or raising `no host` on any input or output when there are
/// none, then a native for each [`DEFAULTING`] row and each [`BINDING`] row,
/// and returns each with its name.
pub(crate) fn natives(heap: &mut Heap, streams: Option<Streams>) -> Vec<(Symbol, NativeHandle)> {
    let [input, output, error] = match streams {
        Some(streams) => [
            Port::reading(streams.input, Content::Textual, true),
            Port::written_through(streams.output),
            Port::written_through(streams.error),
        ],
        None => [
            Port::absent(Direction::Input, Capability::InputStream),
            Port::absent(Direction::Output, Capability::OutputStream),
            Port::absent(Direction::Output, Capability::ErrorStream),
        ],
    };
    let [input, output, error] = [
        ("current-input-port", input),
        ("current-output-port", output),
        ("current-error-port", error),
    ]
    .map(|(name, port)| {
        let port = heap.alloc_port(port);
        let parameter = heap.alloc_parameter(Value::Port(port), None);
        (heap.intern(name), parameter)
    });
    let current = |direction| match direction {
        Direction::Input => input.1,
        Direction::Output => output.1,
    };
    let mut natives = vec![input, output, error];
    for row in DEFAULTING {
        let name = heap.intern(row.name);
        let parameter = current(row.direction);
        let native = heap.alloc_defaulting(name, parameter, row.function);
        natives.push((name, native));
    }
    for &(name, direction) in BINDING {
        let name = heap.intern(name);
        let code = NativeCode::Carried(Carried::Binding {
            name,
            parameter: current(direction),
            direction,
        });
        natives.push((name, heap.alloc_native_slot(code)));
    }
    natives
}

#[cfg(test)]
mod tests;

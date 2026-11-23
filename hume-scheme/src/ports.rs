//! Ports (§6.13).
//!
//! One [`Port`] type covers every port: a direction, whether it carries
//! characters or bytes, whether it is open, a buffer, and what the buffer
//! goes to or comes from. A port procedure narrows its port argument with
//! [`narrow`] or [`narrow_open`], and every write to a port goes through
//! [`Heap::port_mut`], so the heap's live bytes follow the buffer.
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
//! place in the input. A port over a stream gets more input from it when
//! an operation runs out of what is buffered: one `Read::read` of at most
//! [`BUFFER_SIZE`] bytes, of which only whole UTF-8 characters join the
//! text. An operation that scans for its end, such as `read-line`, goes on
//! from where the text ended after a refill, so a scan passes each byte once.
//!
//! A procedure that takes a port as an optional last argument is a
//! [`Defaulting`] row: the VM supplies the current port where it resolves a
//! call that leaves it out, so the procedure always receives its port.

use std::fs::{self, File};
use std::io::{self, BufWriter, ErrorKind, Read, Write};
use std::mem;
use std::path::{Path, PathBuf};

use crate::builtin::{Builtin, BuiltinFn, Indexed, index, range_of};
use crate::bytevectors;
use crate::chars::character;
use crate::code::Arity;
use crate::error::Error;
use crate::heap::{BytevectorHandle, Heap, NativeHandle, PortHandle, StringHandle};
use crate::printer::{PrintMode, print};
use crate::reader::{Reader, Source};
use crate::symbol::{Symbol, SymbolTable};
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

/// What a port holds: its text, or its bytes. Textual output is UTF-8.
enum Buffer {
    Text(String),
    Bytes(Vec<u8>),
}

impl Buffer {
    fn empty(content: Content) -> Self {
        match content {
            Content::Textual => Self::Text(String::new()),
            Content::Binary => Self::Bytes(Vec::new()),
        }
    }

    fn content(&self) -> Content {
        match self {
            Self::Text(_) => Content::Textual,
            Self::Bytes(_) => Content::Binary,
        }
    }

    fn as_bytes(&self) -> &[u8] {
        match self {
            Self::Text(text) => text.as_bytes(),
            Self::Bytes(bytes) => bytes,
        }
    }

    /// Drops the first `count` bytes, which are all consumed.
    fn drain_front(&mut self, count: usize) {
        match self {
            Self::Text(text) => drop(text.drain(..count)),
            Self::Bytes(bytes) => drop(bytes.drain(..count)),
        }
    }

    /// Empties the buffer and keeps its capacity.
    fn clear(&mut self) {
        match self {
            Self::Text(text) => text.clear(),
            Self::Bytes(bytes) => bytes.clear(),
        }
    }

    /// Lowers the capacity to `min` bytes, or to the length when that is
    /// more.
    fn shrink_to(&mut self, min: usize) {
        match self {
            Self::Text(text) => text.shrink_to(min),
            Self::Bytes(bytes) => bytes.shrink_to(min),
        }
    }

    /// The bytes of storage the buffer holds.
    fn capacity(&self) -> usize {
        match self {
            Self::Text(text) => text.capacity(),
            Self::Bytes(bytes) => bytes.capacity(),
        }
    }

    /// The text of a textual port's buffer. A textual procedure calls it
    /// after narrowing its port to a textual one.
    fn as_text(&self) -> &str {
        match self {
            Self::Text(text) => text,
            Self::Bytes(_) => {
                unreachable!("a textual procedure narrowed its port to a textual one")
            }
        }
    }

    /// As [`Buffer::as_text`], to change.
    fn text(&mut self) -> &mut String {
        match self {
            Self::Text(text) => text,
            Self::Bytes(_) => {
                unreachable!("a textual procedure narrowed its port to a textual one")
            }
        }
    }

    /// The bytes of a binary port's buffer. A binary procedure calls it
    /// after narrowing its port to a binary one.
    fn as_binary(&self) -> &[u8] {
        match self {
            Self::Bytes(bytes) => bytes,
            Self::Text(_) => unreachable!("a binary procedure narrowed its port to a binary one"),
        }
    }

    /// As [`Buffer::as_binary`], to change.
    fn bytes(&mut self) -> &mut Vec<u8> {
        match self {
            Self::Bytes(bytes) => bytes,
            Self::Text(_) => unreachable!("a binary procedure narrowed its port to a binary one"),
        }
    }
}

/// What a port's buffer goes to, or comes from.
enum Backing {
    /// Nothing: the buffer is all the port has. Output stays there, which
    /// `get-output-string` and `get-output-bytevector` read back, and input
    /// ends with it.
    Memory,
    /// No host supplied the stream, so any input or output raises `no host`
    /// of the capability named.
    Absent(&'static str),
    /// An output port whose every output call writes its buffer to the
    /// stream.
    Stream(Box<dyn Write>),
    /// An output port whose output calls write their buffer into a buffered
    /// writer over the stream.
    Buffered(BufWriter<Box<dyn Write>>),
    /// An input port whose buffer is refilled from a stream.
    Feed(Feed),
    /// A closed port whose stream was flushed and dropped.
    Released,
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
    /// `buffer`: the bytes of a binary port, the whole characters it and the
    /// carried bytes make for a textual one.
    fn fetch(&mut self, buffer: &mut Buffer) -> io::Result<()> {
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
        match buffer {
            Buffer::Bytes(unread) => unread.extend_from_slice(&self.chunk[..filled]),
            Buffer::Text(text) => self.decode(filled, text),
        }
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
    NoHost(&'static str),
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

/// A port: what its procedures read or write, and where that goes.
pub(crate) struct Port {
    direction: Direction,
    open: bool,
    buffer: Buffer,
    backing: Backing,
    /// An input port's offset in `buffer` of the first unread byte.
    position: usize,
    /// Whether `read` folds the case of identifiers, which `#!fold-case`
    /// and `#!no-fold-case` set for the reads that follow.
    fold_case: bool,
    /// How many bytes the input operations have passed over.
    #[cfg(test)]
    examined: usize,
}

impl Port {
    fn new(direction: Direction, buffer: Buffer, backing: Backing) -> Self {
        Self {
            direction,
            open: true,
            buffer,
            backing,
            position: 0,
            fold_case: false,
            #[cfg(test)]
            examined: 0,
        }
    }

    /// An open output port of `content` that accumulates what is written.
    fn accumulating(content: Content) -> Self {
        Self::new(Direction::Output, Buffer::empty(content), Backing::Memory)
    }

    /// An open input port that reads all of `buffer` and no more.
    fn over(buffer: Buffer) -> Self {
        Self::new(Direction::Input, buffer, Backing::Memory)
    }

    /// An open textual port of `direction` over a stream no host supplied:
    /// each input or output on it raises `no host` of `capability`.
    fn absent(direction: Direction, capability: &'static str) -> Self {
        Self::new(
            direction,
            Buffer::empty(Content::Textual),
            Backing::Absent(capability),
        )
    }

    /// An open textual output port that writes through to `stream`.
    fn written_through(stream: Box<dyn Write>) -> Self {
        Self::new(
            Direction::Output,
            Buffer::empty(Content::Textual),
            Backing::Stream(stream),
        )
    }

    /// An open output port of `content` that buffers what is written, and
    /// writes it to `stream` when the buffer is full, on flush and on close.
    fn buffering(stream: Box<dyn Write>, content: Content) -> Self {
        Self::new(
            Direction::Output,
            Buffer::empty(content),
            Backing::Buffered(BufWriter::with_capacity(BUFFER_SIZE, stream)),
        )
    }

    /// An open input port of `content` that reads `stream`, which may wait
    /// for input when `waits` is set.
    fn reading(stream: Box<dyn Read>, content: Content, waits: bool) -> Self {
        Self::new(
            Direction::Input,
            Buffer::empty(content),
            Backing::Feed(Feed::new(stream, waits)),
        )
    }

    /// The bytes the port's input operations have passed over.
    #[cfg(test)]
    pub(crate) fn examined(&self) -> usize {
        self.examined
    }

    /// [`BUFFER_SIZE`], for the tests of other modules.
    #[cfg(test)]
    pub(crate) const BUFFER_SIZE: usize = BUFFER_SIZE;

    /// The input bytes the port holds: its whole buffer, the text already
    /// read included, and the start of a character its stream is yet to
    /// finish.
    #[cfg(test)]
    pub(crate) fn buffered(&self) -> usize {
        let carried = match &self.backing {
            Backing::Feed(feed) => feed.carried,
            _ => 0,
        };
        self.buffer.as_bytes().len() + carried
    }

    /// The bytes of storage the port's buffers hold.
    pub(crate) fn capacity_bytes(&self) -> usize {
        let backing = match &self.backing {
            Backing::Buffered(writer) => writer.capacity(),
            Backing::Feed(feed) => feed.chunk.len(),
            _ => 0,
        };
        self.buffer.capacity() + backing
    }

    /// Takes the buffer out for an output call to append to, or fails when
    /// the port has no stream to write to.
    fn begin_output(&mut self) -> Result<Buffer, Fault> {
        match self.backing {
            Backing::Memory | Backing::Stream(_) | Backing::Buffered(_) => {
                let empty = Buffer::empty(self.buffer.content());
                Ok(mem::replace(&mut self.buffer, empty))
            }
            Backing::Absent(capability) => Err(Fault::NoHost(capability)),
            Backing::Feed(_) | Backing::Released => {
                unreachable!("an output call narrowed its port to an open output port")
            }
        }
    }

    /// What an output call's buffer is written to: the stream, or the
    /// buffered writer over it. An accumulating port has none.
    fn sink(&mut self) -> Option<&mut dyn Write> {
        match &mut self.backing {
            Backing::Stream(stream) => Some(stream),
            Backing::Buffered(writer) => Some(writer),
            _ => None,
        }
    }

    /// Puts back the buffer [`Port::begin_output`] took, with what the call
    /// appended to it. A stream port writes the buffer to its sink and
    /// empties it, whatever the outcome of the write, keeping at most
    /// [`BUFFER_SIZE`] bytes of its capacity.
    fn end_output(&mut self, mut buffer: Buffer) -> Result<(), Fault> {
        let written = self.sink().map_or(Ok(()), |sink| {
            let written = sink.write_all(buffer.as_bytes());
            buffer.clear();
            buffer.shrink_to(BUFFER_SIZE);
            written
        });
        self.buffer = buffer;
        Ok(written?)
    }

    /// Flushes the sink of a stream output port, and the stream behind it.
    fn flush(&mut self) -> Result<(), Fault> {
        Ok(self.sink().map_or(Ok(()), |sink| sink.flush())?)
    }

    /// Flushes the stream of a stream output port, for the end of an
    /// evaluation, where a failure has nowhere to go. A closed port has no
    /// stream.
    pub(crate) fn flush_for_exit(&mut self) {
        let _ = self.flush();
    }

    /// Closes the port. A stream port flushes, if it writes, and drops its
    /// stream, even when the flush fails. A closed port stays closed.
    fn close(&mut self) -> Result<(), Fault> {
        if !mem::replace(&mut self.open, false) {
            return Ok(());
        }
        let flushed = self.flush();
        if matches!(
            self.backing,
            Backing::Stream(_) | Backing::Buffered(_) | Backing::Feed(_)
        ) {
            self.backing = Backing::Released;
        }
        flushed
    }

    /// Fails when the host supplied no stream for this port.
    fn check_supplied(&self) -> Result<(), Fault> {
        match self.backing {
            Backing::Absent(capability) => Err(Fault::NoHost(capability)),
            Backing::Memory
            | Backing::Stream(_)
            | Backing::Buffered(_)
            | Backing::Feed(_)
            | Backing::Released => Ok(()),
        }
    }

    /// The text a textual input port has not read yet. A port with no
    /// stream has none.
    fn unread_text(&self) -> &str {
        &self.buffer.as_text()[self.position..]
    }

    /// The bytes a binary input port has not read yet. A port with no stream
    /// has none.
    fn unread_bytes(&self) -> &[u8] {
        &self.buffer.as_binary()[self.position..]
    }

    /// Moves the position past `bytes` unread bytes.
    fn advance(&mut self, bytes: usize) {
        self.position += bytes;
        self.examine(bytes);
    }

    /// Counts `bytes` as passed over by an input operation. A no-op outside
    /// tests.
    fn examine(&mut self, bytes: usize) {
        #[cfg(test)]
        {
            self.examined += bytes;
        }
        #[cfg(not(test))]
        let _ = bytes;
    }

    /// Gets more input from the stream of an input port, after dropping the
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
        let feed = match &mut self.backing {
            Backing::Feed(feed) => feed,
            Backing::Absent(capability) => return Err(Fault::NoHost(capability)),
            _ => return Ok(false),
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

    /// The next character, which is not read.
    fn peek_char(&mut self) -> Result<Option<char>, Fault> {
        if self.unread_text().is_empty() && !self.refill()? {
            return Ok(None);
        }
        Ok(self.unread_text().chars().next())
    }

    /// The next byte, which is not read.
    fn peek_u8(&mut self) -> Result<Option<u8>, Fault> {
        if self.unread_bytes().is_empty() && !self.refill()? {
            return Ok(None);
        }
        Ok(self.unread_bytes().first().copied())
    }

    /// Whether the next character or byte, or the end of the input, is there
    /// to be read without waiting: the port holds input, its stream has
    /// ended, or a read of its stream never waits. It asks no stream, so it
    /// fails only for a port with no stream.
    fn ready(&self) -> Result<bool, Fault> {
        self.check_supplied()?;
        Ok(match &self.backing {
            Backing::Feed(feed) => {
                !feed.waits
                    || feed.supply != Supply::Open
                    || self.position < self.buffer.as_bytes().len()
            }
            _ => true,
        })
    }

    /// The next line, or `None` at the end of the input. A line ends at LF,
    /// CR or CR LF, which is read and not part of the line.
    fn take_line(&mut self) -> Result<Option<String>, Fault> {
        self.check_supplied()?;
        let mut source = PortSource {
            port: self,
            failure: None,
        };
        let end = source.find(0, |byte| matches!(byte, b'\n' | b'\r'));
        // A CR that ends the text may be followed by an LF the stream has yet
        // to deliver.
        if source.text().as_bytes()[end..] == *b"\r" {
            source.more();
        }
        if let Some(fault) = source.failure {
            return Err(fault);
        }
        let unread = self.unread_text();
        if unread.is_empty() {
            return Ok(None);
        }
        let ending = match &unread.as_bytes()[end..] {
            [b'\r', b'\n', ..] => 2,
            [_, ..] => 1,
            [] => 0,
        };
        let line = unread[..end].to_owned();
        self.advance(end + ending);
        Ok(Some(line))
    }

    /// The next `count` characters, or as many as there are, or `None` when
    /// none are left and `count` is not 0.
    fn take_text(&mut self, count: usize) -> Result<Option<String>, Fault> {
        self.check_supplied()?;
        // The first `scanned` unread bytes hold `counted` characters.
        let (mut counted, mut scanned) = (0, 0);
        while counted < count {
            let unread = &self.buffer.as_text()[self.position..];
            for c in unread[scanned..].chars().take(count - counted) {
                counted += 1;
                scanned += c.len_utf8();
            }
            if counted < count && !self.refill()? {
                break;
            }
        }
        if count == 0 {
            return Ok(Some(String::new()));
        }
        if scanned == 0 {
            return Ok(None);
        }
        let taken = self.unread_text()[..scanned].to_owned();
        self.advance(scanned);
        Ok(Some(taken))
    }

    /// The next `count` bytes, or as many as there are, or `None` when none
    /// are left and `count` is not 0.
    fn take_bytes(&mut self, count: usize) -> Result<Option<Vec<u8>>, Fault> {
        self.check_supplied()?;
        if count == 0 {
            return Ok(Some(Vec::new()));
        }
        while self.unread_bytes().len() < count && self.refill()? {}
        let bytes = self.unread_bytes();
        if bytes.is_empty() {
            return Ok(None);
        }
        let taken = bytes[..count.min(bytes.len())].to_vec();
        self.advance(taken.len());
        Ok(Some(taken))
    }

    /// Takes the whole port out of its heap slot for a reader to parse, or
    /// fails when the port has no stream to read. The slot holds an empty
    /// placeholder until `read` puts the port back.
    fn take_for_read(&mut self) -> Result<Self, Fault> {
        self.check_supplied()?;
        let placeholder = Self::new(
            Direction::Input,
            Buffer::empty(Content::Textual),
            Backing::Released,
        );
        Ok(mem::replace(self, placeholder))
    }
}

/// A textual input port as a [`Source`]: its unread text, refilled through
/// the port's own [`Port::refill`]. The reader of `read` parses it, and
/// `read-line` scans it.
struct PortSource<'a> {
    port: &'a mut Port,
    /// What stopped a refill. The scan sees the input end there, and the
    /// operation raises the fault whatever the scan found.
    failure: Option<Fault>,
}

impl Source for PortSource<'_> {
    fn text(&self) -> &str {
        self.port.unread_text()
    }

    fn more(&mut self) -> bool {
        if self.failure.is_some() {
            return false;
        }
        match self.port.refill() {
            Ok(grew) => grew,
            Err(fault) => {
                self.failure = Some(fault);
                false
            }
        }
    }
}

/// What a procedure requires of its port argument, or what a port predicate
/// tests. A port of another kind raises `not` and the noun phrase of what
/// the procedure wants, and makes a predicate return `#f`.
#[derive(Clone, Copy)]
enum Wanted {
    Port,
    Input,
    Textual,
    Binary,
    TextualInput,
    BinaryInput,
    Output,
    TextualOutput,
    BinaryOutput,
    StringOutput,
    BytevectorOutput,
}

impl Wanted {
    /// The noun phrase the error names.
    fn name(self) -> &'static str {
        match self {
            Self::Port => "a port",
            Self::Input => "an input port",
            Self::Textual => "a textual port",
            Self::Binary => "a binary port",
            Self::TextualInput => "a textual input port",
            Self::BinaryInput => "a binary input port",
            Self::Output => "an output port",
            Self::TextualOutput => "a textual output port",
            Self::BinaryOutput => "a binary output port",
            Self::StringOutput => "a string output port",
            Self::BytevectorOutput => "a bytevector output port",
        }
    }

    fn admits(self, port: &Port) -> bool {
        let input = port.direction == Direction::Input;
        let output = port.direction == Direction::Output;
        let textual = port.buffer.content() == Content::Textual;
        let binary = port.buffer.content() == Content::Binary;
        let memory = matches!(port.backing, Backing::Memory);
        match self {
            Self::Port => true,
            Self::Input => input,
            Self::Textual => textual,
            Self::Binary => binary,
            Self::TextualInput => input && textual,
            Self::BinaryInput => input && binary,
            Self::Output => output,
            Self::TextualOutput => output && textual,
            Self::BinaryOutput => output && binary,
            Self::StringOutput => output && textual && memory,
            Self::BytevectorOutput => output && binary && memory,
        }
    }
}

/// The port `value` is, when it is one `wanted` admits. Raises `not a port`
/// for any other value, and the error `wanted` names for a port of another
/// kind.
fn narrow(heap: &Heap, value: Value, wanted: Wanted) -> Result<PortHandle, Error> {
    let Value::Port(port) = value else {
        return Err(Error::not_port(Wanted::Port.name(), value));
    };
    if wanted.admits(heap.port(port)) {
        Ok(port)
    } else {
        Err(Error::not_port(wanted.name(), value))
    }
}

/// Raises `not a port` unless `value` is a port, open or closed.
pub(crate) fn check_port(heap: &Heap, value: Value) -> Result<(), Error> {
    narrow(heap, value, Wanted::Port).map(|_| ())
}

/// As [`narrow`], and raises `port closed` for a closed port.
fn narrow_open(heap: &Heap, value: Value, wanted: Wanted) -> Result<PortHandle, Error> {
    let port = narrow(heap, value, wanted)?;
    if heap.port(port).open {
        Ok(port)
    } else {
        Err(Error::port_closed(value))
    }
}

/// A new string of the text of `error`, for the reason an error reports.
fn reason(heap: &mut Heap, error: &io::Error) -> Value {
    Value::String(heap.alloc_string(error.to_string()))
}

/// The error for the failure `error` of the stream behind `port`.
fn stream_failed(heap: &mut Heap, port: PortHandle, error: &io::Error) -> Error {
    let reason = reason(heap, error);
    Error::stream_failed(Value::Port(port), reason)
}

/// The error `fault` raises for `port`.
fn raise(heap: &mut Heap, port: PortHandle, fault: Fault) -> Error {
    match fault {
        Fault::NoHost(capability) => Error::no_host(capability),
        Fault::Stream(error) => stream_failed(heap, port, &error),
        Fault::InvalidUtf8 => Error::invalid_utf8(Value::Port(port)),
    }
}

/// Runs `operation` on `port`, and raises the error of the fault it ends in.
fn operate<R>(
    heap: &mut Heap,
    port: PortHandle,
    operation: impl FnOnce(&mut Port) -> Result<R, Fault>,
) -> Result<R, Error> {
    heap.port_mut(port, operation)
        .map_err(|fault| raise(heap, port, fault))
}

/// Closes `port`. A closed port stays closed, and closing one again has no
/// effect. What an accumulating port holds is kept, and a stream port
/// flushes its stream and releases it.
pub(crate) fn close(heap: &mut Heap, port: PortHandle) -> Result<(), Error> {
    operate(heap, port, Port::close)
}

/// Appends to the buffer of `port`, a port `begin_output` accepts, with
/// `append`, which reads the heap, and ends the call.
fn output(
    heap: &mut Heap,
    port: PortHandle,
    append: impl FnOnce(&Heap, &mut Buffer),
) -> Result<Value, Error> {
    let mut buffer = operate(heap, port, Port::begin_output)?;
    append(heap, &mut buffer);
    operate(heap, port, |port| port.end_output(buffer))?;
    Ok(Value::Unspecified)
}

/// Whether `value` is a port that `wanted` admits, for the predicates that
/// take any object.
fn tells(heap: &Heap, value: Value, wanted: Wanted) -> Result<Value, Error> {
    Ok(Value::Bool(
        matches!(value, Value::Port(port) if wanted.admits(heap.port(port))),
    ))
}

fn is_port(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    tells(heap, arguments[0], Wanted::Port)
}

fn is_input_port(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    tells(heap, arguments[0], Wanted::Input)
}

fn is_output_port(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    tells(heap, arguments[0], Wanted::Output)
}

fn is_textual_port(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    tells(heap, arguments[0], Wanted::Textual)
}

fn is_binary_port(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    tells(heap, arguments[0], Wanted::Binary)
}

/// `input-port-open?` and `output-port-open?`: whether the port is open and
/// flows `direction`.
fn is_open(heap: &Heap, argument: Value, direction: Direction) -> Result<Value, Error> {
    let port = heap.port(narrow(heap, argument, Wanted::Port)?);
    Ok(Value::Bool(port.open && port.direction == direction))
}

fn is_input_port_open(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    is_open(heap, arguments[0], Direction::Input)
}

fn is_output_port_open(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    is_open(heap, arguments[0], Direction::Output)
}

/// `close-port`, `close-input-port` and `close-output-port`: closes the
/// port `argument` names, which must be one `wanted` admits.
fn close_wanted(heap: &mut Heap, argument: Value, wanted: Wanted) -> Result<Value, Error> {
    let port = narrow(heap, argument, wanted)?;
    close(heap, port)?;
    Ok(Value::Unspecified)
}

fn close_port(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    close_wanted(heap, arguments[0], Wanted::Port)
}

fn close_input_port(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    close_wanted(heap, arguments[0], Wanted::Input)
}

fn close_output_port(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    close_wanted(heap, arguments[0], Wanted::Output)
}

fn open_output_string(heap: &mut Heap, _: &mut SymbolTable, _: &[Value]) -> Result<Value, Error> {
    Ok(Value::Port(
        heap.alloc_port(Port::accumulating(Content::Textual)),
    ))
}

fn open_output_bytevector(
    heap: &mut Heap,
    _: &mut SymbolTable,
    _: &[Value],
) -> Result<Value, Error> {
    Ok(Value::Port(
        heap.alloc_port(Port::accumulating(Content::Binary)),
    ))
}

/// §6.13.1: `get-output-string` "returns a string consisting of the
/// characters that have been output to the port so far in the order they
/// were output", a new string each time, also after the port is closed.
fn get_output_string(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    let port = narrow(heap, arguments[0], Wanted::StringOutput)?;
    let text = heap.port(port).buffer.as_text().to_owned();
    Ok(Value::String(heap.alloc_string(text)))
}

/// `get-output-bytevector`, as [`get_output_string`] for the bytes.
fn get_output_bytevector(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    let port = narrow(heap, arguments[0], Wanted::BytevectorOutput)?;
    let bytes = heap.port(port).buffer.as_binary().to_vec();
    Ok(Value::Bytevector(heap.alloc_bytevector(bytes)))
}

/// `open-input-string`: a textual input port over a copy of the string's
/// text, so changing the string afterwards does not change what is read.
fn open_input_string(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    let string = StringHandle::narrow(arguments[0])?;
    let text = heap.string(string).to_str().into_owned();
    Ok(Value::Port(heap.alloc_port(Port::over(Buffer::Text(text)))))
}

/// `open-input-bytevector`, as [`open_input_string`] for the bytes.
fn open_input_bytevector(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    let bytevector = BytevectorHandle::narrow(arguments[0])?;
    let bytes = heap.bytevector(bytevector).to_vec();
    Ok(Value::Port(
        heap.alloc_port(Port::over(Buffer::Bytes(bytes))),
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
/// `filename` names. An output port creates the file or truncates it.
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
            File::create(&path).map(|file| Port::buffering(Box::new(file), content))
        }
    };
    let port = opened.map_err(|error| Error::open_failed(filename, reason(heap, &error)))?;
    Ok(Value::Port(heap.alloc_port(port)))
}

fn open_input_file(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    open_file(heap, arguments[0], Direction::Input, Content::Textual)
}

fn open_binary_input_file(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    open_file(heap, arguments[0], Direction::Input, Content::Binary)
}

fn open_output_file(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    open_file(heap, arguments[0], Direction::Output, Content::Textual)
}

fn open_binary_output_file(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    open_file(heap, arguments[0], Direction::Output, Content::Binary)
}

fn file_exists(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    Ok(Value::Bool(file_path(heap, arguments[0])?.exists()))
}

fn delete_file(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    fs::remove_file(file_path(heap, arguments[0])?)
        .map_err(|error| Error::delete_failed(arguments[0], reason(heap, &error)))?;
    Ok(Value::Unspecified)
}

fn eof_object(_: &mut Heap, _: &mut SymbolTable, _: &[Value]) -> Result<Value, Error> {
    Ok(Value::Eof)
}

fn is_eof_object(_: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    Ok(Value::Bool(matches!(arguments[0], Value::Eof)))
}

/// `read port`: the next datum of the port's unread text, and the port left
/// just past it. The port is out of the heap while the reader runs, and is
/// put back where the reader stopped whatever the outcome.
fn read(heap: &mut Heap, symbols: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let handle = narrow_open(heap, arguments[0], Wanted::TextualInput)?;
    let mut port = operate(heap, handle, Port::take_for_read)?;
    let fold_case = port.fold_case;
    let mut source = PortSource {
        port: &mut port,
        failure: None,
    };
    let mut reader = Reader::over(&mut source, fold_case);
    let result = reader.read(heap, symbols);
    let (stop, folds_case) = (reader.position(), reader.folds_case());
    #[cfg(test)]
    let examined = reader.examined();
    let failure = source.failure;
    port.position += stop;
    port.fold_case = folds_case;
    #[cfg(test)]
    port.examine(examined);
    heap.port_mut(handle, |slot| *slot = port);
    if let Some(fault) = failure {
        return Err(raise(heap, handle, fault));
    }
    match result {
        Ok(datum) => Ok(datum.unwrap_or(Value::Eof)),
        Err(error) => Err(Error::read_error(error)),
    }
}

fn read_char(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let port = narrow_open(heap, arguments[0], Wanted::TextualInput)?;
    operate(heap, port, |port| {
        Ok(port.peek_char()?.map_or(Value::Eof, |c| {
            port.advance(c.len_utf8());
            Value::Char(c)
        }))
    })
}

fn peek_char(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let port = narrow_open(heap, arguments[0], Wanted::TextualInput)?;
    let c = operate(heap, port, Port::peek_char)?;
    Ok(c.map_or(Value::Eof, Value::Char))
}

fn read_u8(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let port = narrow_open(heap, arguments[0], Wanted::BinaryInput)?;
    operate(heap, port, |port| {
        Ok(port.peek_u8()?.map_or(Value::Eof, |byte| {
            port.advance(1);
            Value::Fixnum(i64::from(byte))
        }))
    })
}

fn peek_u8(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let port = narrow_open(heap, arguments[0], Wanted::BinaryInput)?;
    let byte = operate(heap, port, |port| port.peek_u8())?;
    Ok(byte.map_or(Value::Eof, |byte| Value::Fixnum(i64::from(byte))))
}

fn char_ready(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let port = narrow_open(heap, arguments[0], Wanted::TextualInput)?;
    operate(heap, port, |port| port.ready()).map(Value::Bool)
}

fn u8_ready(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let port = narrow_open(heap, arguments[0], Wanted::BinaryInput)?;
    operate(heap, port, |port| port.ready()).map(Value::Bool)
}

fn read_line(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let port = narrow_open(heap, arguments[0], Wanted::TextualInput)?;
    let line = operate(heap, port, Port::take_line)?;
    Ok(line.map_or(Value::Eof, |line| Value::String(heap.alloc_string(line))))
}

/// `read-string k port`.
fn read_string(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let count = index(arguments[0])?;
    let port = narrow_open(heap, arguments[1], Wanted::TextualInput)?;
    let text = operate(heap, port, |port| port.take_text(count))?;
    Ok(text.map_or(Value::Eof, |text| Value::String(heap.alloc_string(text))))
}

/// `read-bytevector k port`.
fn read_bytevector(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    let count = index(arguments[0])?;
    let port = narrow_open(heap, arguments[1], Wanted::BinaryInput)?;
    let bytes = operate(heap, port, |port| port.take_bytes(count))?;
    Ok(bytes.map_or(Value::Eof, |bytes| {
        Value::Bytevector(heap.alloc_bytevector(bytes))
    }))
}

/// `read-bytevector! bytevector port [start [end]]`: reads into the range,
/// and returns the count of bytes read.
fn read_bytevector_into(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    let (bytevector, range) = range_of::<BytevectorHandle>(heap, arguments[0], &arguments[2..])?;
    let port = narrow_open(heap, arguments[1], Wanted::BinaryInput)?;
    heap.check_writable(arguments[0])?;
    let Some(bytes) = operate(heap, port, |port| port.take_bytes(range.len()))? else {
        return Ok(Value::Eof);
    };
    heap.bytevector_write(bytevector, range.start, &bytes);
    Ok(Value::count(bytes.len()))
}

/// `display`, `write`, `write-shared` and `write-simple` of `arguments[0]`
/// to the port `arguments[1]`, in `mode`.
fn print_to(
    heap: &mut Heap,
    symbols: &SymbolTable,
    arguments: &[Value],
    mode: PrintMode,
) -> Result<Value, Error> {
    let port = narrow_open(heap, arguments[1], Wanted::TextualOutput)?;
    output(heap, port, |heap, buffer| {
        print(heap, symbols, arguments[0], mode, buffer.text());
    })
}

fn display(
    heap: &mut Heap,
    symbols: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    print_to(heap, symbols, arguments, PrintMode::Display)
}

fn write(heap: &mut Heap, symbols: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    print_to(heap, symbols, arguments, PrintMode::Write)
}

fn write_shared(
    heap: &mut Heap,
    symbols: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    print_to(heap, symbols, arguments, PrintMode::WriteShared)
}

fn write_simple(
    heap: &mut Heap,
    symbols: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    print_to(heap, symbols, arguments, PrintMode::WriteSimple)
}

fn newline(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let port = narrow_open(heap, arguments[0], Wanted::TextualOutput)?;
    output(heap, port, |_, buffer| buffer.text().push('\n'))
}

fn write_char(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let c = character(arguments[0])?;
    let port = narrow_open(heap, arguments[1], Wanted::TextualOutput)?;
    output(heap, port, |_, buffer| buffer.text().push(c))
}

fn write_u8(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let byte = bytevectors::byte(arguments[0])?;
    let port = narrow_open(heap, arguments[1], Wanted::BinaryOutput)?;
    output(heap, port, |_, buffer| buffer.bytes().push(byte))
}

/// `write-string string port [start [end]]`: the characters of the range.
fn write_string(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let (string, range) = range_of::<StringHandle>(heap, arguments[0], &arguments[2..])?;
    let port = narrow_open(heap, arguments[1], Wanted::TextualOutput)?;
    output(heap, port, |heap, buffer| {
        buffer
            .text()
            .extend(heap.string(string).slice(range).chars());
    })
}

/// `write-bytevector bytevector port [start [end]]`: the bytes of the range.
fn write_bytevector(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    let (bytevector, range) = range_of::<BytevectorHandle>(heap, arguments[0], &arguments[2..])?;
    let port = narrow_open(heap, arguments[1], Wanted::BinaryOutput)?;
    output(heap, port, |heap, buffer| {
        buffer
            .bytes()
            .extend_from_slice(&heap.bytevector(bytevector)[range]);
    })
}

/// `flush-output-port`. Output reaches an accumulating port's buffer as it
/// is written, so only a stream port has anything to flush.
fn flush_output_port(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    let port = narrow_open(heap, arguments[0], Wanted::Output)?;
    operate(heap, port, Port::flush)?;
    Ok(Value::Unspecified)
}

/// The port procedures that never default a port, each under its report
/// name.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::native("port?", Arity::Exactly(1), is_port),
    Builtin::native("input-port?", Arity::Exactly(1), is_input_port),
    Builtin::native("output-port?", Arity::Exactly(1), is_output_port),
    Builtin::native("textual-port?", Arity::Exactly(1), is_textual_port),
    Builtin::native("binary-port?", Arity::Exactly(1), is_binary_port),
    Builtin::native("input-port-open?", Arity::Exactly(1), is_input_port_open),
    Builtin::native("output-port-open?", Arity::Exactly(1), is_output_port_open),
    Builtin::native("close-port", Arity::Exactly(1), close_port),
    Builtin::native("close-input-port", Arity::Exactly(1), close_input_port),
    Builtin::native("close-output-port", Arity::Exactly(1), close_output_port),
    Builtin::native("open-output-string", Arity::Exactly(0), open_output_string),
    Builtin::native("get-output-string", Arity::Exactly(1), get_output_string),
    Builtin::native(
        "open-output-bytevector",
        Arity::Exactly(0),
        open_output_bytevector,
    ),
    Builtin::native(
        "get-output-bytevector",
        Arity::Exactly(1),
        get_output_bytevector,
    ),
    Builtin::native("open-input-string", Arity::Exactly(1), open_input_string),
    Builtin::native(
        "open-input-bytevector",
        Arity::Exactly(1),
        open_input_bytevector,
    ),
    Builtin::native("open-input-file", Arity::Exactly(1), open_input_file),
    Builtin::native(
        "open-binary-input-file",
        Arity::Exactly(1),
        open_binary_input_file,
    ),
    Builtin::native("open-output-file", Arity::Exactly(1), open_output_file),
    Builtin::native(
        "open-binary-output-file",
        Arity::Exactly(1),
        open_binary_output_file,
    ),
    Builtin::native("file-exists?", Arity::Exactly(1), file_exists),
    Builtin::native("delete-file", Arity::Exactly(1), delete_file),
    Builtin::native("eof-object", Arity::Exactly(0), eof_object),
    Builtin::native("eof-object?", Arity::Exactly(1), is_eof_object),
];

/// A builtin that takes the current port of `direction` as its argument
/// `at` when a call leaves it out, and accepts `arity` argument counts
/// without it.
struct Defaulting {
    name: &'static str,
    arity: Arity,
    function: BuiltinFn,
    direction: Direction,
    at: usize,
}

impl Defaulting {
    /// A builtin whose only argument is its port.
    const fn only_port(name: &'static str, function: BuiltinFn, direction: Direction) -> Self {
        Self {
            name,
            arity: Arity::Between { min: 0, max: 1 },
            function,
            direction,
            at: 0,
        }
    }

    /// A builtin whose argument 0 is what it writes, or the count or
    /// bytevector it reads, and whose port is its argument 1.
    const fn after_operand(
        name: &'static str,
        max: usize,
        function: BuiltinFn,
        direction: Direction,
    ) -> Self {
        Self {
            name,
            arity: Arity::Between { min: 1, max },
            function,
            direction,
            at: 1,
        }
    }
}

/// The procedures that default their port.
const DEFAULTING: &[Defaulting] = &[
    Defaulting::only_port("newline", newline, Direction::Output),
    Defaulting::only_port("flush-output-port", flush_output_port, Direction::Output),
    Defaulting::after_operand("write", 2, write, Direction::Output),
    Defaulting::after_operand("write-shared", 2, write_shared, Direction::Output),
    Defaulting::after_operand("write-simple", 2, write_simple, Direction::Output),
    Defaulting::after_operand("display", 2, display, Direction::Output),
    Defaulting::after_operand("write-char", 2, write_char, Direction::Output),
    Defaulting::after_operand("write-u8", 2, write_u8, Direction::Output),
    Defaulting::after_operand("write-string", 4, write_string, Direction::Output),
    Defaulting::after_operand("write-bytevector", 4, write_bytevector, Direction::Output),
    Defaulting::only_port("read", read, Direction::Input),
    Defaulting::only_port("read-char", read_char, Direction::Input),
    Defaulting::only_port("peek-char", peek_char, Direction::Input),
    Defaulting::only_port("read-line", read_line, Direction::Input),
    Defaulting::only_port("char-ready?", char_ready, Direction::Input),
    Defaulting::only_port("read-u8", read_u8, Direction::Input),
    Defaulting::only_port("peek-u8", peek_u8, Direction::Input),
    Defaulting::only_port("u8-ready?", u8_ready, Direction::Input),
    Defaulting::after_operand("read-string", 2, read_string, Direction::Input),
    Defaulting::after_operand("read-bytevector", 2, read_bytevector, Direction::Input),
    Defaulting::after_operand(
        "read-bytevector!",
        4,
        read_bytevector_into,
        Direction::Input,
    ),
];

/// The procedures that call a procedure with a current port bound to the
/// port of a file they open, each with its name and the direction of the port.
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
pub(crate) fn natives(
    heap: &mut Heap,
    symbols: &mut SymbolTable,
    streams: Option<Streams>,
) -> Vec<(Symbol, NativeHandle)> {
    let [input, output, error] = match streams {
        Some(streams) => [
            Port::reading(streams.input, Content::Textual, true),
            Port::written_through(streams.output),
            Port::written_through(streams.error),
        ],
        None => [
            Port::absent(Direction::Input, "input stream"),
            Port::absent(Direction::Output, "output stream"),
            Port::absent(Direction::Output, "error stream"),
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
        (symbols.intern(name), parameter)
    });
    let current = |direction| match direction {
        Direction::Input => input.1,
        Direction::Output => output.1,
    };
    let mut natives = vec![input, output, error];
    for row in DEFAULTING {
        let name = symbols.intern(row.name);
        let parameter = current(row.direction);
        let native = heap.alloc_defaulting(name, row.arity, parameter, row.function, row.at);
        natives.push((name, native));
    }
    for &(name, direction) in BINDING {
        let name = symbols.intern(name);
        natives.push((
            name,
            heap.alloc_binding(name, current(direction), direction),
        ));
    }
    natives
}

#[cfg(test)]
mod tests;

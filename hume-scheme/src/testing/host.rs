//! A host whose streams, clock and files a test steers.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::rc::Rc;
use std::time::Duration;

use crate::host::Host;

/// What a test stream received: the bytes, how many `write` and `flush`
/// calls brought them, and whether the stream was dropped. While `fail` is
/// set, every `write` and `flush` fails.
#[derive(Default)]
pub(crate) struct StreamLog {
    bytes: RefCell<Vec<u8>>,
    writes: Cell<usize>,
    flushes: Cell<usize>,
    dropped: Cell<bool>,
    failing: Cell<bool>,
}

impl StreamLog {
    /// A new stream that records into this log.
    pub(crate) fn stream(self: &Rc<Self>) -> Box<dyn Write> {
        Box::new(LoggedStream(Rc::clone(self)))
    }

    pub(crate) fn text(&self) -> String {
        String::from_utf8(self.bytes.borrow().clone()).expect("the stream received UTF-8")
    }

    pub(crate) fn bytes(&self) -> Vec<u8> {
        self.bytes.borrow().clone()
    }

    pub(crate) fn writes(&self) -> usize {
        self.writes.get()
    }

    pub(crate) fn flushes(&self) -> usize {
        self.flushes.get()
    }

    pub(crate) fn is_dropped(&self) -> bool {
        self.dropped.get()
    }

    /// Makes every later `write` and `flush` of the stream fail, or succeed
    /// again.
    pub(crate) fn set_failing(&self, failing: bool) {
        self.failing.set(failing);
    }
}

/// The stream of a [`StreamLog`].
struct LoggedStream(Rc<StreamLog>);

impl Write for LoggedStream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.0.failing.get() {
            return Err(io::Error::other("disk full"));
        }
        self.0.writes.set(self.0.writes.get() + 1);
        self.0.bytes.borrow_mut().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.0.failing.get() {
            return Err(io::Error::other("disk full"));
        }
        self.0.flushes.set(self.0.flushes.get() + 1);
        Ok(())
    }
}

impl Drop for LoggedStream {
    fn drop(&mut self) {
        self.0.dropped.set(true);
    }
}

/// What a test input stream delivers: the bytes it was given, at most a
/// given count of them per `read` call. It counts every `read` call, and
/// records when it is dropped. While `failing` is set, every `read` fails,
/// and while `fails_when_drained` is set, the next `read` with no bytes to
/// deliver fails and clears it.
#[derive(Default)]
pub(crate) struct InputLog {
    pending: RefCell<VecDeque<u8>>,
    per_read: Cell<usize>,
    reads: Cell<usize>,
    failing: Cell<bool>,
    fails_when_drained: Cell<bool>,
    dropped: Cell<bool>,
}

impl InputLog {
    /// Gives the stream `bytes` to deliver, `per_read` at most per `read`
    /// call, after what it holds already.
    pub(crate) fn provide(&self, bytes: &[u8], per_read: usize) {
        self.pending.borrow_mut().extend(bytes);
        self.per_read.set(per_read);
    }

    /// A new stream that delivers from this log.
    pub(crate) fn stream(self: &Rc<Self>) -> Box<dyn Read> {
        Box::new(LoggedInput(Rc::clone(self)))
    }

    pub(crate) fn reads(&self) -> usize {
        self.reads.get()
    }

    pub(crate) fn is_dropped(&self) -> bool {
        self.dropped.get()
    }

    /// Makes every later `read` of the stream fail, or succeed again.
    pub(crate) fn set_failing(&self, failing: bool) {
        self.failing.set(failing);
    }

    /// Makes the next `read` that finds no bytes to deliver fail, once.
    pub(crate) fn fail_once_when_drained(&self) {
        self.fails_when_drained.set(true);
    }
}

/// The stream of an [`InputLog`].
struct LoggedInput(Rc<InputLog>);

impl Read for LoggedInput {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.reads.set(self.0.reads.get() + 1);
        if self.0.failing.get() {
            return Err(io::Error::other("broken pipe"));
        }
        let mut pending = self.0.pending.borrow_mut();
        if pending.is_empty() && self.0.fails_when_drained.replace(false) {
            return Err(io::Error::other("broken pipe"));
        }
        let count = buffer.len().min(self.0.per_read.get()).min(pending.len());
        for (slot, byte) in buffer.iter_mut().zip(pending.drain(..count)) {
            *slot = byte;
        }
        Ok(count)
    }
}

impl Drop for LoggedInput {
    fn drop(&mut self) {
        self.0.dropped.set(true);
    }
}

/// A [`Host`] a test steers: it sets the clock, gives the input stream its
/// bytes and reads what the output and error streams received through its
/// own copy, which shares them with the one the interpreter owns.
#[derive(Clone, Default)]
pub(crate) struct TestHost {
    pub(crate) second: Rc<Cell<f64>>,
    pub(crate) jiffy: Rc<Cell<Duration>>,
    pub(crate) input: Rc<InputLog>,
    pub(crate) output: Rc<StreamLog>,
    pub(crate) error: Rc<StreamLog>,
    /// Why the host refuses every change to the files, when it does.
    pub(crate) file_changes: Rc<RefCell<Option<String>>>,
}

impl Host for TestHost {
    fn input(&mut self) -> Box<dyn Read> {
        self.input.stream()
    }

    fn output(&mut self) -> Box<dyn Write> {
        self.output.stream()
    }

    fn error(&mut self) -> Box<dyn Write> {
        self.error.stream()
    }

    fn current_second(&self) -> f64 {
        self.second.get()
    }

    fn current_jiffy(&self) -> Duration {
        self.jiffy.get()
    }

    fn command_line(&self) -> Vec<String> {
        ["hume", "--flag", "x y"].map(str::to_owned).to_vec()
    }

    fn environment_variables(&self) -> Vec<(String, String)> {
        [("HOME", "/home/test"), ("EDITOR", "hume")]
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .to_vec()
    }

    fn permit_file_change(&self) -> Result<(), String> {
        self.file_changes.borrow().clone().map_or(Ok(()), Err)
    }
}

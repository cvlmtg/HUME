//! What the host gives the interpreter's `Host`: the streams behind the
//! current ports, the clock, the command line and the environment.
//!
//! What a script writes to the current output port is held as `Trace`
//! lines, and what it writes to the current error port as `Error` lines. A
//! write never fails. Inside an `#:inline-output` command the held text
//! reaches the terminal before a program the command runs takes it over,
//! and when the command ends, so it keeps its order with the program's
//! output. Anywhere else the editor reports each line as a message.

use std::cell::RefCell;
use std::io::{self, Read, Write};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use hume_core::Severity;
use hume_platform::dirs::{CodeAt, Dirs};
use hume_platform::path::AbsolutePath;
use hume_scheme::Host;

use crate::outside::Outside;
use crate::run_state::RunOutput;

/// Where a [`SchemeHost`](super::SchemeHost) reads the time, which its
/// creator supplies so a test can hold it and move it forward.
pub trait ScriptClock: 'static {
    /// The current monotonic time: `current-jiffy` counts from the time of
    /// the host's creation on this clock.
    fn now(&self) -> Instant;

    /// The current wall-clock time: `current-second` counts from the Unix
    /// epoch on this clock.
    fn wall_now(&self) -> SystemTime;
}

/// How a finished line of a port ended.
enum LineEnd {
    /// The script wrote the line break.
    Written,
    /// The held output ended the line, at a switch of port or the end of a
    /// run.
    Forced,
}

/// One finished entry of the held output.
enum Entry {
    /// A line a port wrote.
    Line {
        severity: Severity,
        text: String,
        end: LineEnd,
    },
    /// A message a native logged.
    Log { severity: Severity, text: String },
}

impl Entry {
    fn into_message(self) -> (Severity, String) {
        match self {
            Self::Line { severity, text, .. } | Self::Log { severity, text } => (severity, text),
        }
    }
}

/// The text a run wrote and the messages its natives logged: finished
/// entries in the order they were made, and the last line of a port while it
/// has no line break yet.
#[derive(Default)]
pub(super) struct HeldOutput {
    queue: Vec<Entry>,
    /// The unfinished last line, with the severity of the stream that wrote
    /// it.
    held: Option<(Severity, String)>,
}

impl HeldOutput {
    fn write(&mut self, severity: Severity, text: &str) {
        if self
            .held
            .as_ref()
            .is_some_and(|(held, _)| *held != severity)
        {
            self.end_line();
        }
        let mut segments = text.split('\n');
        let unfinished = segments.next_back().unwrap_or_default();
        for segment in segments {
            let mut line = self.held.take().map_or_else(String::new, |(_, line)| line);
            line.push_str(segment);
            self.queue.push(Entry::Line {
                severity,
                text: line,
                end: LineEnd::Written,
            });
        }
        if !unfinished.is_empty() {
            self.held
                .get_or_insert_with(|| (severity, String::new()))
                .1
                .push_str(unfinished);
        }
    }

    /// Whether a port wrote text that [`Self::take_port_text`] would take.
    fn has_port_text(&self) -> bool {
        self.held.is_some()
            || self
                .queue
                .iter()
                .any(|entry| matches!(entry, Entry::Line { .. }))
    }

    /// Finishes the unfinished last line, if there is one.
    pub(super) fn end_line(&mut self) {
        if let Some((severity, text)) = self.held.take() {
            self.queue.push(Entry::Line {
                severity,
                text,
                end: LineEnd::Forced,
            });
        }
    }

    /// Queues a message at once. The unfinished line stays held and joins
    /// the queue when it ends.
    pub(super) fn log(&mut self, severity: Severity, text: String) {
        self.queue.push(Entry::Log { severity, text });
    }

    /// Every finished entry, in the order it was made.
    pub(super) fn take_messages(&mut self) -> Vec<(Severity, String)> {
        std::mem::take(&mut self.queue)
            .into_iter()
            .map(Entry::into_message)
            .collect()
    }

    /// Every finished entry, left in place.
    #[cfg(any(test, feature = "test-util"))]
    pub(super) fn messages(&self) -> Vec<(Severity, String)> {
        self.queue
            .iter()
            .map(|entry| match entry {
                Entry::Line { severity, text, .. } | Entry::Log { severity, text } => {
                    (*severity, text.clone())
                }
            })
            .collect()
    }

    /// The text the ports wrote, finished lines and the unfinished one, in
    /// order and removed from the output: a line ends in `'\n'` only if the
    /// script wrote that break. The logged messages stay queued.
    pub(super) fn take_port_text(&mut self) -> Vec<(Severity, String)> {
        let mut ported = Vec::new();
        let mut kept = Vec::new();
        for entry in self.queue.drain(..) {
            match entry {
                Entry::Line {
                    severity,
                    text: mut line,
                    end,
                } => {
                    if matches!(end, LineEnd::Written) {
                        line.push('\n');
                    }
                    ported.push((severity, line));
                }
                log @ Entry::Log { .. } => kept.push(log),
            }
        }
        self.queue = kept;
        ported.extend(self.held.take());
        ported
    }
}

/// A run's [`RunOutput`] over the held output: a message queues behind the
/// lines already written, and the terminal is released by writing the text
/// the ports wrote to it.
pub(super) struct HeldRunOutput<'a>(pub(super) &'a RefCell<HeldOutput>);

impl RunOutput for HeldRunOutput<'_> {
    fn log(&mut self, severity: Severity, text: String) {
        self.0.borrow_mut().log(severity, text);
    }

    /// Writes the text the scripts wrote and the output still holds, so the
    /// program that runs next starts below that text and the text is not
    /// also reported as a message.
    fn release_to_terminal(&mut self) -> Result<(), String> {
        let held = self.0.borrow_mut().take_port_text();
        write_held(held, &mut io::stdout().lock(), &mut io::stderr().lock())
            .map_err(|e| e.to_string())
    }

    fn holds_port_text(&self) -> bool {
        self.0.borrow().has_port_text()
    }
}

/// Writes held port text in order, an Error line to `stderr` and any other to
/// `stdout`, flushing after each. The first failed write ends it.
pub(super) fn write_held(
    held: Vec<(Severity, String)>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> io::Result<()> {
    for (severity, text) in held {
        let stream: &mut dyn Write = if severity == Severity::Error {
            &mut *stderr
        } else {
            &mut *stdout
        };
        stream.write_all(text.as_bytes())?;
        stream.flush()?;
    }
    Ok(())
}

/// A current output or error port's stream: what it writes joins the held
/// output under the severity of its port.
struct Stream {
    severity: Severity,
    output: Rc<RefCell<HeldOutput>>,
}

impl Write for Stream {
    /// Never fails. The interpreter writes whole strings, so `bytes` is
    /// UTF-8.
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.output
            .borrow_mut()
            .write(self.severity, &String::from_utf8_lossy(bytes));
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The stream behind the current input port: the editor owns the terminal,
/// so a script has no input to read.
struct NoInput;

impl Read for NoInput {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "a script has no input to read",
        ))
    }
}

/// The interpreter's `Host`, over the creator's clock and the process the
/// host was built in.
pub(super) struct ProcessHost {
    clock: Box<dyn ScriptClock>,
    epoch: Instant,
    command_line: Vec<String>,
    /// The entries whose name and value are UTF-8, as the process stored
    /// them.
    environment: Vec<(String, String)>,
    output: Rc<RefCell<HeldOutput>>,
    outside: Outside,
}

impl ProcessHost {
    pub(super) fn new(
        clock: impl ScriptClock,
        output: Rc<RefCell<HeldOutput>>,
        outside: Outside,
    ) -> Self {
        Self {
            epoch: clock.now(),
            clock: Box::new(clock),
            command_line: std::env::args_os()
                .map(|argument| argument.to_string_lossy().into_owned())
                .collect(),
            environment: std::env::vars_os()
                .filter_map(|(name, value)| {
                    Some((name.into_string().ok()?, value.into_string().ok()?))
                })
                .collect(),
            output,
            outside,
        }
    }

    fn stream(&self, severity: Severity) -> Box<dyn Write> {
        Box::new(Stream {
            severity,
            output: Rc::clone(&self.output),
        })
    }
}

impl Host for ProcessHost {
    fn input(&mut self) -> Box<dyn Read> {
        Box::new(NoInput)
    }

    fn output(&mut self) -> Box<dyn Write> {
        self.stream(Severity::Trace)
    }

    fn error(&mut self) -> Box<dyn Write> {
        self.stream(Severity::Error)
    }

    fn current_second(&self) -> f64 {
        match self.clock.wall_now().duration_since(UNIX_EPOCH) {
            Ok(since) => since.as_secs_f64(),
            Err(before) => -before.duration().as_secs_f64(),
        }
    }

    fn current_jiffy(&self) -> Duration {
        self.clock.now().saturating_duration_since(self.epoch)
    }

    fn command_line(&self) -> Vec<String> {
        self.command_line.clone()
    }

    fn environment_variable(&self, name: &str) -> Option<String> {
        self.environment.iter().find_map(|(stored, value)| {
            // The process block on Windows ignores case.
            let same = if cfg!(windows) {
                stored.eq_ignore_ascii_case(name)
            } else {
                stored == name
            };
            same.then(|| value.clone())
        })
    }

    fn environment_variables(&self) -> Vec<(String, String)> {
        self.environment.clone()
    }

    fn permit_file_change(&self) -> Result<(), String> {
        refuse_outside(&self.outside, &self.output, "a file change")
    }
}

/// `Err` where the code running now is refused `what`, which the interpreter
/// does itself with no run to ask. The refusal is logged to `output` when
/// it is the first of its kind.
pub(super) fn refuse_outside(
    outside: &Outside,
    output: &RefCell<HeldOutput>,
    what: &str,
) -> Result<(), String> {
    match outside.refuse(what) {
        None => Ok(()),
        Some(refused) => Err(refused.logged(|severity, line| {
            output.borrow_mut().log(severity, line);
        })),
    }
}

/// `Err` where the code running now may not load `file`: it is restricted,
/// and `file` is outside the folders HUME runs its own code from, down to a
/// git repository, so what it holds is outside code. The disk is read only
/// for a restricted run.
pub(super) fn permit_load(
    outside: &Outside,
    output: &RefCell<HeldOutput>,
    dirs: &Dirs,
    file: &AbsolutePath,
) -> Result<(), String> {
    let own = || matches!(dirs.code_at(|at| outside.owns(at), file), Ok(CodeAt::Own));
    if !outside.restricted() || own() {
        return Ok(());
    }
    refuse_outside(outside, output, "load")
}

#[cfg(test)]
mod tests;

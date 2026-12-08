//! What the host gives the interpreter's `Host`: the streams behind the
//! current ports, the clock, the command line and the environment.

use std::cell::RefCell;
use std::io::{self, Read, Write};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use hume_core::Severity;
use hume_scheme::Host;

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

/// The text a run wrote, as lines: finished ones, which are messages, and
/// the last one while it has no line break yet.
#[derive(Default)]
pub(super) struct HeldOutput {
    messages: Vec<(Severity, String)>,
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
            self.messages.push((severity, line));
        }
        if !unfinished.is_empty() {
            self.held
                .get_or_insert_with(|| (severity, String::new()))
                .1
                .push_str(unfinished);
        }
    }

    /// Finishes the unfinished last line, if there is one, as a message.
    pub(super) fn end_line(&mut self) {
        self.messages.extend(self.held.take());
    }

    pub(super) fn take_messages(&mut self) -> Vec<(Severity, String)> {
        std::mem::take(&mut self.messages)
    }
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
}

impl ProcessHost {
    pub(super) fn new(clock: impl ScriptClock, output: Rc<RefCell<HeldOutput>>) -> Self {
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
        }
    }

    fn stream(&self, severity: Severity) -> Box<dyn Write> {
        Box::new(Stream {
            severity,
            output: Rc::clone(&self.output),
        })
    }
}

/// Whether the process environment names `stored` and `asked` alike: the
/// process block on Windows ignores case.
fn same_variable(stored: &str, asked: &str) -> bool {
    if cfg!(windows) {
        stored.eq_ignore_ascii_case(asked)
    } else {
        stored == asked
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
        self.environment
            .iter()
            .find_map(|(stored, value)| same_variable(stored, name).then(|| value.clone()))
    }

    fn environment_variables(&self) -> Vec<(String, String)> {
        self.environment.clone()
    }
}

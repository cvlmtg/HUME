//! The embedder's side of the interpreter: the streams behind the initial
//! current ports, the clock, the command line and the environment.
//!
//! The crate reads none of them itself. An interpreter built without a host
//! raises `no host` of the capability a call needs, except for
//! `jiffies-per-second`, which is a constant.

use std::fmt;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use crate::builtin::Builtin;
use crate::error::Error;
use crate::heap::{Heap, NativeHandle, StringHandle};
use crate::lists;
use crate::native::Closed;
use crate::sequence::Indexed;
use crate::strings;
use crate::symbol::Symbol;
use crate::value::Value;

/// What an embedder supplies to an interpreter built with
/// [`Interpreter::with_host`](crate::Interpreter::with_host).
pub trait Host: 'static {
    /// The stream behind the initial current input port, asked for once,
    /// when the interpreter is built. The interpreter reads it in chunks as
    /// input is wanted, and decodes it as UTF-8.
    fn input(&mut self) -> Box<dyn Read>;

    /// The stream behind the initial current output port. The interpreter
    /// asks for it once, when it is built, and writes to it on every output
    /// call, so the host chooses its own buffering.
    fn output(&mut self) -> Box<dyn Write>;

    /// The stream behind the initial current error port, asked for once.
    fn error(&mut self) -> Box<dyn Write>;

    /// The current time in seconds since an epoch of the host's choosing,
    /// which `current-second` returns.
    fn current_second(&self) -> f64;

    /// The time since an epoch the host fixes for its life, which
    /// `current-jiffy` returns in nanoseconds.
    fn current_jiffy(&self) -> Duration;

    /// The arguments `command-line` returns.
    fn command_line(&self) -> Vec<String>;

    /// The value of the environment variable `name`, if it is set. The
    /// default searches [`Host::environment_variables`].
    fn environment_variable(&self, name: &str) -> Option<String> {
        self.environment_variables()
            .into_iter()
            .find_map(|(variable, value)| (variable == name).then_some(value))
    }

    /// Every environment variable, as a name and its value.
    fn environment_variables(&self) -> Vec<(String, String)>;

    /// Asked before a procedure creates, truncates or deletes a file. `Err`
    /// refuses the change for the reason given, and the procedure raises a
    /// file error with it.
    fn permit_file_change(&self) -> Result<(), String>;
}

/// Proof that the host lets a procedure change a file: only
/// [`permit_file_change`] makes one, and the changes are its methods.
pub(crate) struct FileChange(());

impl FileChange {
    /// Creates the file at `path`, or truncates it.
    pub(crate) fn create(&self, path: &Path) -> io::Result<File> {
        File::create(path)
    }

    /// Deletes the file at `path`.
    pub(crate) fn delete(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }
}

/// `Err`, with the reason, when `host` refuses a change to a file. An
/// interpreter without a host refuses none.
pub(crate) fn permit_file_change(host: Option<&dyn Host>) -> Result<FileChange, String> {
    host.map_or(Ok(()), Host::permit_file_change)?;
    Ok(FileChange(()))
}

/// What a call can need of the host, which an interpreter built without one
/// raises `no host` of.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Capability {
    InputStream,
    OutputStream,
    ErrorStream,
    Clock,
    CommandLine,
    EnvironmentVariables,
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InputStream => "input stream",
            Self::OutputStream => "output stream",
            Self::ErrorStream => "error stream",
            Self::Clock => "clock",
            Self::CommandLine => "command line",
            Self::EnvironmentVariables => "environment variables",
        })
    }
}

/// The jiffy clock counts nanoseconds.
const JIFFIES_PER_SECOND: i64 = 1_000_000_000;

fn jiffies_per_second(_: &mut Heap) -> Result<Value, Error> {
    Ok(Value::Fixnum(JIFFIES_PER_SECOND))
}

/// The host procedure that needs no host.
pub(crate) const PROCEDURES: &[Builtin] =
    &[Builtin::nullary("jiffies-per-second", jiffies_per_second)];

/// What a host native computes from the host and its arguments, by the
/// arguments it takes.
#[derive(Clone, Copy)]
enum HostCall {
    Nullary(fn(&dyn Host, &mut Heap) -> Result<Value, Error>),
    Unary(fn(&dyn Host, &mut Heap, Value) -> Result<Value, Error>),
}

/// A procedure that asks the host. Called without one, it raises `no host`
/// of `capability`.
struct HostNative {
    name: &'static str,
    capability: Capability,
    call: HostCall,
}

fn current_second(host: &dyn Host, _: &mut Heap) -> Result<Value, Error> {
    Ok(Value::Flonum(host.current_second()))
}

fn current_jiffy(host: &dyn Host, _: &mut Heap) -> Result<Value, Error> {
    i64::try_from(host.current_jiffy().as_nanos())
        .map(Value::Fixnum)
        .map_err(|_| Error::exact_overflow(&[]))
}

/// `command-line`: a new list, whose strings are immutable.
fn command_line(host: &dyn Host, heap: &mut Heap) -> Result<Value, Error> {
    let arguments: Vec<Value> = host
        .command_line()
        .into_iter()
        .map(|argument| strings::frozen(heap, argument))
        .collect();
    Ok(lists::from_slice(heap, &arguments))
}

fn get_environment_variable(host: &dyn Host, heap: &mut Heap, name: Value) -> Result<Value, Error> {
    let name = StringHandle::narrow(name)?;
    let value = host.environment_variable(&heap.string(name).to_str());
    Ok(value.map_or(Value::Bool(false), |value| strings::frozen(heap, value)))
}

/// `get-environment-variables`: a new alist, immutable throughout.
fn get_environment_variables(host: &dyn Host, heap: &mut Heap) -> Result<Value, Error> {
    let entries: Vec<Value> = host
        .environment_variables()
        .into_iter()
        .map(|(name, value)| {
            let name = Value::String(heap.alloc_string(name));
            let value = Value::String(heap.alloc_string(value));
            Value::Pair(heap.cons(name, value))
        })
        .collect();
    let alist = lists::from_slice(heap, &entries);
    heap.freeze(alist);
    Ok(alist)
}

const NATIVES: &[HostNative] = &[
    HostNative {
        name: "current-second",
        capability: Capability::Clock,
        call: HostCall::Nullary(current_second),
    },
    HostNative {
        name: "current-jiffy",
        capability: Capability::Clock,
        call: HostCall::Nullary(current_jiffy),
    },
    HostNative {
        name: "command-line",
        capability: Capability::CommandLine,
        call: HostCall::Nullary(command_line),
    },
    HostNative {
        name: "get-environment-variable",
        capability: Capability::EnvironmentVariables,
        call: HostCall::Unary(get_environment_variable),
    },
    HostNative {
        name: "get-environment-variables",
        capability: Capability::EnvironmentVariables,
        call: HostCall::Nullary(get_environment_variables),
    },
];

/// The host, or `no host` of `capability` when there is none.
fn present(host: &Option<Rc<dyn Host>>, capability: Capability) -> Result<&dyn Host, Error> {
    host.as_deref().ok_or_else(|| Error::no_host(capability))
}

/// Allocates a native for each of [`NATIVES`] over `host`, and returns each
/// with its name.
pub(crate) fn natives(heap: &mut Heap, host: Option<Rc<dyn Host>>) -> Vec<(Symbol, NativeHandle)> {
    NATIVES
        .iter()
        .map(|row| {
            let name = heap.intern(row.name);
            let host = host.clone();
            let capability = row.capability;
            let closed = match row.call {
                HostCall::Nullary(call) => Closed::Nullary(Box::new(move |heap| {
                    call(present(&host, capability)?, heap)
                })),
                HostCall::Unary(call) => Closed::Unary(Box::new(move |heap, a| {
                    call(present(&host, capability)?, heap, a)
                })),
            };
            let native = heap.alloc_closed(name, closed);
            (name, native)
        })
        .collect()
}

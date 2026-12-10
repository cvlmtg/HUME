//! Times the workloads in [`workloads`] on hume-scheme and on Steel 0.8.3,
//! the baseline hume-scheme is measured against.
//!
//! `cargo bench -p hume-scheme --bench vm` runs every workload on every
//! engine, each in a process of its own under macOS's `/usr/bin/time -l`,
//! and prints a Markdown table: per engine, the instructions retired and
//! the cycles per run, net of a process that only sets up, and the median
//! run's wall time, then Steel's wall time divided by the program engine's.
//! The startup row gives the instructions and cycles of one start, net of a
//! process that starts half as many times, and the median start. `RUNS`
//! sets the runs per process (default 5), `ROWS` keeps the rows whose name
//! contains its text, and `ENGINES` keeps the engines its comma-separated
//! list names. The engines:
//!
//! - `eval`: the workload's definitions evaluated in the REPL environment.
//! - `program`: the definitions as a library a program imports, where the
//!   standard procedures' locations are immutable.
//! - `steel`: the definitions run in a Steel engine.
//!
//! `run <engine> <workload> <runs>` and `startup <engine> <runs>` are the
//! processes the table runs. Each prints the median run in nanoseconds and
//! the value, or exits with status 2 when the engine cannot run the
//! workload. A hume-scheme engine that raises an error fails the process
//! with a message naming the workload and the error, and that fails the
//! table.

use std::env;
use std::process::{Command, exit};
use std::time::{Duration, Instant};

use hume_scheme::{
    Arity, Bound, BoundNative, Embedding, Fresh, Heap, Interpreter, LibraryNamePart,
    NamedParameter, Native, Parameters, PrintMode, Rooted, Value, print,
};
use steel::SteelVal;
use steel::steel_vm::engine::Engine;
use steel::steel_vm::register_fn::RegisterFn;

mod workloads;

use workloads::{COMMON, ROUND_TRIPS, Run, WORKLOADS, Workload};

/// Each engine, with how many starts the startup row compares with twice as
/// many: enough that one start stands out from the cost of the process,
/// and few for Steel, whose start takes tens of milliseconds.
const ENGINES: [(&str, usize); 3] = [("eval", 200), ("program", 200), ("steel", 5)];

const DEFAULT_RUNS: usize = 5;

/// What a process that cannot run its workload exits with.
const UNSUPPORTED: i32 = 2;

fn main() {
    let args: Vec<String> = env::args().skip(1).filter(|arg| arg != "--bench").collect();
    match args.as_slice() {
        [] => table(),
        [startup, engine, runs] if startup == STARTUP => {
            let runs = runs.parse().expect("a run count");
            let median = start_ups(engine, runs);
            println!("{} -", median.as_nanos());
        }
        [run, engine, workload, runs] if run == "run" => {
            let workload = &WORKLOADS[workload.parse::<usize>().expect("a workload index")];
            let runs = runs.parse().expect("a run count");
            let outcome = match engine.as_str() {
                "eval" => hume_eval(workload, runs).map(Outcome::Ran),
                "program" => hume_program(workload, runs),
                // Steel lacks features some workloads use, so an error from
                // Steel means it cannot run the workload.
                "steel" => {
                    Ok(steel(workload, runs).map_or_else(Outcome::Unsupported, Outcome::Ran))
                }
                other => panic!("no engine {other}"),
            };
            match outcome {
                Ok(Outcome::Ran(timed)) => println!("{} {}", timed.median.as_nanos(), timed.value),
                Ok(Outcome::Unsupported(reason)) => {
                    eprintln!("{reason}");
                    exit(UNSUPPORTED);
                }
                Err(error) => {
                    eprintln!("{}: the {engine} engine raised {error}", workload.name);
                    exit(1);
                }
            }
        }
        _ => panic!("usage: vm [run <engine> <workload> <runs> | startup <engine> <runs>]"),
    }
}

/// The median of an engine's runs of a workload, and the last run's value.
struct Timed {
    median: Duration,
    value: String,
}

/// How an engine's runs of a workload went.
enum Outcome {
    Ran(Timed),
    /// The engine cannot run the workload, for this reason.
    Unsupported(String),
}

/// One engine's measurement of one workload.
struct Measured {
    instructions: f64,
    cycles: f64,
    median: Duration,
    value: String,
}

impl Measured {
    fn cells(&self) -> String {
        format!(
            "{:.1} | {:.1} | {:.2}",
            self.instructions / 1e6,
            self.cycles / 1e6,
            self.median.as_secs_f64() * 1e3
        )
    }
}

/// The name of the row that times a start.
const STARTUP: &str = "startup";

fn table() {
    if !cfg!(target_os = "macos") {
        eprintln!("the table counts instructions with macOS's /usr/bin/time -l");
        exit(1);
    }
    let runs: usize =
        env::var("RUNS").map_or(DEFAULT_RUNS, |runs| runs.parse().expect("RUNS is a count"));
    let rows = env::var("ROWS").ok();
    let kept = |name: &str| rows.as_deref().is_none_or(|rows| name.contains(rows));
    let named = env::var("ENGINES").ok();
    let engines: Vec<(&str, usize)> = ENGINES
        .into_iter()
        .filter(|(engine, _)| {
            named
                .as_deref()
                .is_none_or(|named| named.split(',').any(|name| name == *engine))
        })
        .collect();
    println!(
        "Instructions retired (Mi), cycles (Mc) and median wall time (ms), per run of \
         {runs} runs, and per start for startup.\n"
    );
    print!("| workload |");
    for (engine, _) in &engines {
        print!(" {engine} Mi | {engine} Mc | {engine} ms |");
    }
    println!(" steel ÷ program ms |");
    println!("|---|{}", "--:|".repeat(3 * engines.len() + 1));
    if kept(STARTUP) {
        print!("| {STARTUP} |");
        let mut times = Times::default();
        for &(engine, starts) in &engines {
            let once =
                counted(&[STARTUP, engine, &starts.to_string()]).expect("every engine starts");
            let twice = counted(&[STARTUP, engine, &(2 * starts).to_string()])
                .expect("every engine starts");
            let measured = net(&twice, &once, starts);
            print!(" {} |", measured.cells());
            times.note(engine, &measured);
        }
        println!(" {} |", times.ratio());
    }
    let mut notes = Vec::new();
    for (index, workload) in WORKLOADS.iter().enumerate() {
        if !kept(workload.name) {
            continue;
        }
        print!("| {} |", workload.name);
        let mut hume_values = Vec::new();
        let mut steel_value = None;
        let mut times = Times::default();
        for &(engine, _) in &engines {
            match measure(engine, index, runs) {
                Some(measured) => {
                    print!(" {} |", measured.cells());
                    times.note(engine, &measured);
                    match engine {
                        "steel" => steel_value = Some(measured.value),
                        _ => hume_values.push(measured.value),
                    }
                }
                None => print!(" n/a | n/a | n/a |"),
            }
        }
        println!(" {} |", times.ratio());
        let Some(hume_value) = hume_values.first() else {
            continue;
        };
        assert!(
            hume_values.iter().all(|value| value == hume_value),
            "{}: eval and program return different values: {hume_values:?}",
            workload.name
        );
        // Two implementations may print one value differently, so a Steel
        // value that differs is a note, not a failure.
        if let Some(steel_value) = steel_value.filter(|value| value != hume_value) {
            notes.push(format!(
                "- {}: hume-scheme returns `{hume_value}`, Steel `{steel_value}`.",
                workload.name
            ));
        }
    }
    if !notes.is_empty() {
        println!("\n{}", notes.join("\n"));
    }
}

/// The median wall times of Steel and of the program engine in one row.
#[derive(Default)]
struct Times {
    steel: Option<Duration>,
    program: Option<Duration>,
}

impl Times {
    fn note(&mut self, engine: &str, measured: &Measured) {
        match engine {
            "steel" => self.steel = Some(measured.median),
            "program" => self.program = Some(measured.median),
            _ => {}
        }
    }

    /// Steel's time divided by the program engine's, which stays
    /// comparable across machine states that slow both alike.
    fn ratio(&self) -> String {
        match (self.steel, self.program) {
            (Some(steel), Some(program)) => {
                format!("{:.1}", steel.as_secs_f64() / program.as_secs_f64())
            }
            _ => "n/a".to_owned(),
        }
    }
}

/// `timed`'s totals per run, net of `setup`'s.
fn net(timed: &Measured, setup: &Measured, runs: usize) -> Measured {
    Measured {
        instructions: (timed.instructions - setup.instructions) / runs as f64,
        cycles: (timed.cycles - setup.cycles) / runs as f64,
        median: timed.median,
        value: timed.value.clone(),
    }
}

/// `engine` on workload `index`: `runs` runs, net of a process that only
/// sets up, or `None` when the engine cannot run it.
fn measure(engine: &str, index: usize, runs: usize) -> Option<Measured> {
    let index = index.to_string();
    let setup = counted(&["run", engine, &index, "0"])?;
    let timed = counted(&["run", engine, &index, &runs.to_string()])?;
    Some(net(&timed, &setup, runs))
}

/// A process of the bench with `arguments`, under `/usr/bin/time -l`,
/// with its totals.
fn counted(arguments: &[&str]) -> Option<Measured> {
    let program = env::current_exe().expect("the bench's own path");
    let output = Command::new("/usr/bin/time")
        .arg("-l")
        .arg(program)
        .args(arguments)
        .output()
        .expect("/usr/bin/time runs");
    if output.status.code() == Some(UNSUPPORTED) {
        return None;
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{arguments:?}: {stderr}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let (median, value) = stdout
        .trim()
        .split_once(' ')
        .expect("the median run and the value");
    let count = |name: &str| -> f64 {
        stderr
            .lines()
            .find_map(|line| line.trim().strip_suffix(name))
            .and_then(|count| count.trim().parse().ok())
            .unwrap_or_else(|| panic!("no {name} in {stderr}"))
    };
    Some(Measured {
        instructions: count("instructions retired"),
        cycles: count("cycles elapsed"),
        median: Duration::from_nanos(median.parse().expect("nanoseconds")),
        value: value.to_owned(),
    })
}

/// The median of `runs` runs of `run`, and the value of the last. With no
/// runs, for a process that only sets up, the median is zero.
fn median_of(
    runs: usize,
    mut run: impl FnMut() -> Result<String, String>,
) -> Result<Timed, String> {
    let mut times = Vec::with_capacity(runs);
    let mut value = "-".to_owned();
    for _ in 0..runs {
        let start = Instant::now();
        value = run()?;
        times.push(start.elapsed());
    }
    times.sort_unstable();
    let middle = times.len() / 2;
    let median = match times.len() {
        0 => Duration::ZERO,
        count if count % 2 == 1 => times[middle],
        _ => (times[middle - 1] + times[middle]) / 2,
    };
    Ok(Timed { median, value })
}

/// The median of `runs` start-ups of `engine`: a fresh interpreter
/// ready to evaluate, and for a program the standard library imported.
fn start_ups(engine: &str, runs: usize) -> Duration {
    let started = median_of(runs, || {
        match engine {
            "eval" => drop(hume()),
            "program" => {
                let mut interpreter = hume();
                interpreter
                    .run_program(&mut 0, "start", "(import (scheme base))")
                    .map_err(|halt| format!("{halt:?}"))?;
            }
            "steel" => drop(Engine::new()),
            other => panic!("no engine {other}"),
        }
        Ok("-".to_owned())
    });
    started.expect("every engine starts").median
}

fn written(value: &Fresh<'_, Value>) -> String {
    let mut text = String::new();
    print(
        value.heap(),
        *value.get(),
        PrintMode::Write,
        &mut text,
        usize::MAX,
    );
    text
}

/// The embedding of the bench's interpreters: a run lends its natives the
/// count of their calls, which each call adds one to.
struct Bench;

impl Embedding for Bench {
    type Context<'c> = u64;
}

/// Counts the call in `calls` and returns `value`.
fn count_call(calls: &mut u64, value: Value) -> Result<Value, hume_scheme::Error> {
    *calls += 1;
    Ok(value)
}

fn noop0(calls: &mut u64, _: &mut Heap, _: &[Value]) -> Result<Value, hume_scheme::Error> {
    count_call(calls, Value::Fixnum(1))
}

fn noop1(calls: &mut u64, _: &mut Heap, arguments: &[Value]) -> Result<Value, hume_scheme::Error> {
    count_call(calls, arguments[0])
}

/// The parameters of `native-request`: those of the `request` procedure of
/// the keyword calls workload.
const REQUEST: Parameters = Parameters {
    required: 4,
    optional: 0,
    named: &[
        optional_named("feature"),
        optional_named("to"),
        optional_named("unavailable"),
        optional_named("allow-stale"),
        optional_named("supersede"),
        optional_named("require-focus"),
        optional_named("tracked"),
    ],
    rest: false,
};

const fn optional_named(name: &'static str) -> NamedParameter {
    NamedParameter {
        name,
        required: false,
    }
}

/// `native-request`: the sum of the positional arguments and of the named
/// ones the call supplied.
struct NativeRequest;

impl BoundNative<Bench> for NativeRequest {
    fn parameters(&self) -> Parameters {
        REQUEST
    }

    fn call(
        &self,
        calls: &mut u64,
        _: &mut Heap,
        arguments: Bound<'_>,
    ) -> Result<Value, hume_scheme::Error> {
        let supplied = (0..REQUEST.named.len()).filter_map(|index| arguments.named(index));
        let sum = arguments
            .required()
            .iter()
            .copied()
            .chain(supplied)
            .map(|value| match value {
                Value::Fixnum(n) => n,
                _ => 0,
            })
            .sum();
        count_call(calls, Value::Fixnum(sum))
    }
}

/// The interpreter each hume-scheme engine runs on, which defines the
/// library `(bench natives)`.
fn hume() -> Interpreter<Bench> {
    let mut interpreter = Interpreter::<Bench>::default();
    interpreter.set_recursion_limit(1_000_000);
    let name = ["bench", "natives"].map(|part| LibraryNamePart::Identifier(part.into()));
    interpreter.define_library(
        &name,
        &[
            Native::<Bench>::new("noop0", Arity::Exactly(0), noop0),
            Native::<Bench>::new("noop1", Arity::Exactly(1), noop1),
            Native::<Bench>::new("noop3", Arity::Exactly(3), noop1),
            Native::<Bench>::with_parameters("native-request", &NativeRequest),
        ],
    );
    interpreter
}

fn hume_eval(workload: &Workload, runs: usize) -> Result<Timed, String> {
    let mut interpreter = hume();
    let mut calls = 0;
    let definitions = format!(
        "{}\n{COMMON}\n{}",
        import_form(workload),
        workload.definitions
    );
    interpreter
        .eval(&mut calls, "definitions", &definitions)
        .map_err(|halt| format!("{halt:?}"))?;
    let source = match workload.run {
        Run::Expression(source) => source.to_owned(),
        Run::Compile(build) => build(),
        Run::RoundTrip => {
            let identity = interpreter
                .eval(&mut calls, "identity", "identity")
                .map(|identity| identity.root(*identity.get()))
                .map_err(|halt| format!("{halt:?}"))?;
            return median_of(runs, || round_trips(&mut interpreter, &identity));
        }
    };
    median_of(runs, || {
        let value = interpreter
            .eval(&mut calls, workload.name, &source)
            .map_err(|halt| format!("{halt:?}"))?;
        Ok(written(&value))
    })
}

/// [`ROUND_TRIPS`] calls of `procedure`, each with its index, and the
/// `write` text of the last one's value.
fn round_trips(interpreter: &mut Interpreter<Bench>, procedure: &Rooted) -> Result<String, String> {
    let mut text = String::new();
    let mut calls = 0;
    for index in 0..ROUND_TRIPS {
        let argument = interpreter.root(Value::Fixnum(index));
        let value = interpreter
            .call(&mut calls, procedure, &[&argument])
            .map_err(|halt| format!("{halt:?}"))?;
        if index + 1 == ROUND_TRIPS {
            text = written(&value);
        }
    }
    Ok(text)
}

/// The names `definitions` defines as procedures or macros at the start of
/// a line, where every top-level definition in [`workloads`] begins.
fn defined_names(definitions: &str) -> Vec<&str> {
    definitions
        .lines()
        .filter_map(|line| {
            line.strip_prefix("(define (")
                .or_else(|| line.strip_prefix("(define-syntax "))
        })
        .filter_map(|rest| rest.split([' ', ')']).next())
        .collect()
}

/// The standard libraries whose procedures the workloads' definitions call.
const LIBRARY_IMPORTS: &str = "(scheme base) (scheme char) (scheme read) (scheme write)";

/// The form that imports the provided libraries `workload` needs into the
/// environment its definitions are evaluated in, if it needs any.
fn import_form(workload: &Workload) -> String {
    match workload.imports {
        "" => String::new(),
        imports => format!("(import {imports})"),
    }
}

/// The workload's definitions as a library a program imports.
fn hume_program(workload: &Workload, runs: usize) -> Result<Outcome, String> {
    let mut interpreter = hume();
    let definitions = format!("{COMMON}\n{}", workload.definitions);
    let exports = defined_names(&definitions).join(" ");
    let library = format!(
        "(define-library (bench) (export {exports}) (import {LIBRARY_IMPORTS} {}) (begin {definitions}))",
        workload.imports
    );
    interpreter.set_library_resolver(move |_| Ok(("bench.sld".to_owned(), library.clone())));
    let mut calls = 0;
    interpreter
        .run_program(&mut calls, "warm", "(import (scheme base) (bench))")
        .map_err(|halt| format!("{halt:?}"))?;
    let source = match workload.run {
        Run::Expression(source) => source.to_owned(),
        Run::Compile(build) => build(),
        Run::RoundTrip => {
            let identity = interpreter
                .run_program(&mut calls, "identity", "(import (bench)) identity")
                .map(|identity| identity.root(*identity.get()))
                .map_err(|halt| format!("{halt:?}"))?;
            return median_of(runs, || round_trips(&mut interpreter, &identity)).map(Outcome::Ran);
        }
    };
    let program = format!("(import (scheme base) (bench))\n{source}");
    median_of(runs, || {
        let value = interpreter
            .run_program(&mut calls, workload.name, &program)
            .map_err(|halt| format!("{halt:?}"))?;
        Ok(written(&value))
    })
    .map(Outcome::Ran)
}

fn steel(workload: &Workload, runs: usize) -> Result<Timed, String> {
    let mut steel = Engine::new();
    steel.register_fn("noop0", || 1isize);
    steel.register_fn("noop1", |x: isize| x);
    steel.register_fn("noop3", |x: isize, _: isize, _: isize| x);
    let definitions = format!(
        "{COMMON}\n{}",
        workload.steel.unwrap_or(workload.definitions)
    );
    steel
        .compile_and_run_raw_program(definitions)
        .map_err(|error| error.to_string())?;
    let source = match workload.run {
        Run::Expression(source) => source.to_owned(),
        Run::Compile(build) => build(),
        Run::RoundTrip => {
            return median_of(runs, || {
                let mut value = SteelVal::Void;
                for index in 0..ROUND_TRIPS {
                    value = steel
                        .call_function_by_name_with_args(
                            "identity",
                            vec![SteelVal::IntV(index as isize)],
                        )
                        .map_err(|error| error.to_string())?;
                }
                Ok(value.to_string())
            });
        }
    };
    median_of(runs, || {
        let values = steel
            .compile_and_run_raw_program(source.clone())
            .map_err(|error| error.to_string())?;
        Ok(values.last().map_or("-".to_owned(), ToString::to_string))
    })
}

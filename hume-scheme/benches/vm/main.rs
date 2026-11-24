use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use hume_scheme::{Arity, Interpreter, Value};

mod workloads;

use workloads::{COMMON, ROUND_TRIPS, Run, WORKLOADS, compile_source};

/// An interpreter with the natives the workloads call, [`COMMON`] and every
/// workload's definitions.
fn interpreter() -> Interpreter {
    let mut interpreter = Interpreter::new();
    interpreter.define_native("noop0", Arity::Exactly(0), |_, _, _| Ok(Value::Fixnum(1)));
    interpreter.define_native("noop1", Arity::Exactly(1), |_, _, arguments| {
        Ok(arguments[0])
    });
    interpreter.define_native("noop3", Arity::Exactly(3), |_, _, arguments| {
        Ok(arguments[0])
    });
    interpreter
        .eval("common", COMMON)
        .expect("the common definitions evaluate");
    for workload in WORKLOADS {
        interpreter
            .eval(workload.name, workload.definitions)
            .expect("a workload's definitions evaluate");
    }
    interpreter
}

fn vm(c: &mut Criterion) {
    let mut interpreter = interpreter();
    let compiled = compile_source();
    let identity = interpreter
        .eval("identity", "identity")
        .expect("identity is defined");
    let mut group = c.benchmark_group("vm");
    group.sample_size(10);
    for workload in WORKLOADS {
        group.bench_function(workload.name, |b| match workload.run {
            Run::Expression(source) | Run::Natives(source) => b.iter(|| {
                interpreter
                    .eval(workload.name, black_box(source))
                    .expect("a workload runs")
            }),
            Run::RoundTrip => b.iter(|| {
                for index in 0..ROUND_TRIPS {
                    interpreter
                        .call(identity, &[Value::Fixnum(black_box(index))])
                        .expect("identity returns");
                }
            }),
            Run::Compile => b.iter(|| {
                interpreter
                    .eval(workload.name, black_box(&compiled))
                    .expect("the compiled source runs")
            }),
        });
    }
    group.finish();
}

criterion_group!(benches, vm);
criterion_main!(benches);

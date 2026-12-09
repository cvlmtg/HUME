use super::*;
use crate::ScriptCall;
use crate::attribution::{EntryId, PluginId};

/// `host.call` of `callback` with `args`, whose value is a fixnum.
fn call_for_fixnum(host: &mut SchemeHost, callback: &Callback, args: Vec<ScriptValue>) -> i64 {
    let rooted = host
        .call(ScriptCall::new(callback.clone(), args), 1000, &mut NullHost)
        .outcome
        .unwrap_or_else(|halted| panic!("the call halts: {halted:?}"));
    read_rooted(host, &rooted, |_, value| match value {
        Value::Fixnum(n) => n,
        other => panic!("the call gives {other:?}, not a fixnum"),
    })
}

fn plugin() -> Provenance {
    let id = EntryId::main(PluginId::parse("core:test-plugin").expect("a valid plugin id"));
    Provenance::invoked_by_user(Rc::new(Owner::Plugin(id)))
}

fn same_provenance(a: &Provenance, b: &Provenance) -> bool {
    a.owner == b.owner && a.behalf == b.behalf
}

#[test]
fn a_procedure_is_captured_for_the_count_it_accepts_and_refused_otherwise() {
    let (mut host, _) = host();
    captured(&mut host, 1, "(lambda (x) x)");

    let Halted::Error(report) = halted(&mut host, "(capture 1 (lambda (x y) x))") else {
        panic!("a refusal is an error");
    };
    assert_eq!(
        report.lines().next(),
        Some("proc: expected a procedure that accepts 1 argument #<procedure>")
    );
    let Halted::Error(report) = halted(&mut host, "(capture 1 5)") else {
        panic!("a refusal is an error");
    };
    assert_eq!(report.lines().next(), Some("proc: expected a procedure 5"));
}

#[test]
fn a_captured_callback_carries_the_provenance_of_the_run_that_captured_it() {
    let (mut host, _) = host();
    let provenance = plugin();
    let callback = captured_as(&mut host, provenance.clone(), 1, "(lambda (x) x)");
    assert!(same_provenance(callback.provenance(), &provenance));
}

#[test]
fn a_captured_callback_survives_collections_and_gets_its_argument_back() {
    let (mut host, _) = host();
    let callback = captured(
        &mut host,
        1,
        r#"(let ((prefix (make-string 3 #\a))) (lambda (x) (string-append prefix x)))"#,
    );
    host.eval(
        "churn",
        "(let loop ((i 0)) (when (< i 100000) (make-vector 10 i) (loop (+ i 1))))",
        1000,
        &mut NullHost,
    )
    .outcome
    .expect("the churn runs");
    host.interpreter.collect_idle();

    let rooted = host
        .call(
            ScriptCall::new(callback, vec![ScriptValue::String("b".into())]),
            1000,
            &mut NullHost,
        )
        .outcome
        .expect("the call returns");
    let text = read_rooted(&host, &rooted, text_of);
    assert_eq!(text, "aaab");
}

#[test]
fn a_call_is_credited_to_the_provenance_of_its_callback() {
    let (mut host, _) = host();
    let provenance = plugin();
    let callback = captured_as(
        &mut host,
        provenance.clone(),
        0,
        "(lambda () (+ (* 10 (owner-code)) (behalf-code)))",
    );
    // A plugin's code, run because the user asked: owner 3, behalf 2.
    assert_eq!(call_for_fixnum(&mut host, &callback, vec![]), 32);

    let inner = captured_as(
        &mut host,
        provenance.clone(),
        0,
        "(lambda () (capture 0 (lambda () 1)))",
    );
    let rooted = host
        .call(ScriptCall::new(inner, vec![]), 1000, &mut NullHost)
        .outcome
        .expect("the call returns");
    let second = read_rooted(&host, &rooted, |heap, value| {
        heap.opaque::<Captured>(value)
            .expect("the body captured a callback")
            .callback
            .clone()
    });
    assert!(same_provenance(second.provenance(), &provenance));
}

#[test]
fn a_call_past_its_budget_is_interrupted_and_the_next_call_goes() {
    let (mut host, _) = host();
    let looping = captured(&mut host, 0, "(lambda () (let loop () (loop)))");
    let quick = captured(&mut host, 0, "(lambda () 5)");

    let started = Instant::now();
    let outcome = host
        .call(ScriptCall::new(looping, vec![]), 1000, &mut NullHost)
        .outcome;
    assert_eq!(
        outcome,
        Err(Halted::Interrupted(
            "interrupted: ran past its 1000 ms budget".into()
        ))
    );
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "the budget took {:?}",
        started.elapsed()
    );
    assert_eq!(call_for_fixnum(&mut host, &quick, vec![]), 5);
}

#[test]
fn a_call_flushes_the_unfinished_line_its_callback_wrote() {
    let (mut host, _) = host();
    let writer = captured(&mut host, 0, r#"(lambda () (display "y"))"#);
    host.call(ScriptCall::new(writer, vec![]), 1000, &mut NullHost)
        .outcome
        .expect("the call returns");
    assert_eq!(
        host.take_pending_messages(),
        vec![(Severity::Trace, "y".to_owned())]
    );
}

#[test]
fn a_procedure_a_datum_eval_made_reports_no_location() {
    let (mut host, _) = host();
    let procedure = captured(
        &mut host,
        1,
        "(eval '(lambda (x) (car x)) (interaction-environment))",
    );
    let Err(Halted::Error(report)) = host
        .call(
            ScriptCall::new(procedure, vec![ScriptValue::Int(1)]),
            1000,
            &mut NullHost,
        )
        .outcome
    else {
        panic!("(car 1) raises");
    };
    assert_eq!(report.lines().count(), 1, "{report}");
}

/// A call whose argument is the only handle left on a closure over a box:
/// the callee makes the interpreter collect, then reads the box through
/// `read`, an expression over `arg`.
fn the_callee_reads_the_box_of_its_argument(arg: impl FnOnce(Rooted) -> ScriptValue, read: &str) {
    let (mut host, _) = host();
    let closure = host
        .eval_source_for_value(
            r#"(let ((cell (box "alive"))) (lambda () (unbox cell)))"#,
            &mut NullHost,
        )
        .expect("the closure evaluates");
    let callee = captured(
        &mut host,
        1,
        &format!(
            "(lambda (arg)
               (let loop ((i 0)) (when (< i 100000) (make-vector 10 i) (loop (+ i 1))))
               {read})"
        ),
    );
    let rooted = host
        .call(
            ScriptCall::new(callee, vec![arg(closure)]),
            1000,
            &mut NullHost,
        )
        .outcome
        .expect("the call returns");
    assert_eq!(read_rooted(&host, &rooted, text_of), "alive");
}

#[test]
fn a_held_argument_reaches_the_callee_and_outlives_its_collections() {
    the_callee_reads_the_box_of_its_argument(ScriptValue::Held, "(arg)");
}

#[test]
fn a_held_value_inside_a_pair_reaches_the_callee_and_outlives_its_collections() {
    the_callee_reads_the_box_of_its_argument(
        |closure| {
            ScriptValue::Pair(
                Box::new(ScriptValue::Held(closure)),
                Box::new(ScriptValue::Int(0)),
            )
        },
        "((car arg))",
    );
}

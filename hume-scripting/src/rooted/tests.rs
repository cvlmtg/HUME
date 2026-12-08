use super::*;
use steel::steel_vm::engine::Engine;

/// One full collection frees every cell no root reaches; the allocations
/// after it sweep the cursor past every freed slot, so a dead cell is
/// overwritten with `"junk"`.
const CHURN: &str = r#"
    (#%gc-collect)
    (let loop ((i 0)) (when (< i 200000) (box "junk") (loop (+ i 1))))
"#;

fn last_value(engine: &mut Engine, source: &str) -> SteelVal {
    engine
        .compile_and_run_raw_program(source.to_owned())
        .expect("the source evaluates")
        .pop()
        .expect("the source produces a value")
}

#[test]
fn a_rooted_closure_keeps_its_captured_box_across_a_collection() {
    let mut engine = Engine::new();
    let closure = Rooted::new(last_value(
        &mut engine,
        r#"(let ((cell (box "alive"))) (lambda () (unbox cell)))"#,
    ));

    engine
        .compile_and_run_raw_program(CHURN.to_owned())
        .expect("the churn evaluates");
    let read = engine.call_function_with_args(closure.value().clone(), vec![]);

    assert!(
        matches!(&read, Ok(SteelVal::StringV(s)) if s.as_str() == "alive"),
        "got {read:?}"
    );
}

#[test]
fn only_values_that_can_reach_the_heap_are_rooted() {
    let mut engine = Engine::new();
    let atoms = [
        SteelVal::BoolV(true),
        SteelVal::IntV(1),
        SteelVal::NumV(1.5),
        SteelVal::CharV('x'),
        SteelVal::Void,
        SteelVal::StringV("s".into()),
        SteelVal::SymbolV("s".into()),
    ];
    for atom in atoms {
        assert!(!Rooted::new(atom.clone()).is_rooted(), "{atom:?}");
    }
    for source in ["(list 1 2)", "(hash 'a 1)", "(lambda () 1)", "(box 1)"] {
        let value = last_value(&mut engine, source);
        assert!(Rooted::new(value).is_rooted(), "{source}");
    }
}

/// A queued call whose argument reaches a closure over a `(box …)` only
/// through `arg`, run after every other handle on the closure is gone. The
/// callee collects, then reads the box.
fn queued_closure_reads_its_box(arg: impl FnOnce(Rooted) -> crate::ScriptValue, read: &str) {
    use crate::testing::null_host::NullHost;

    let mut host = crate::ScriptingHost::for_testing(&hume_platform::dirs::Dirs::none());
    let closure = host
        .eval_source_for_value(
            r#"(let ((cell (box "alive"))) (lambda () (unbox cell)))"#,
            &mut NullHost,
        )
        .expect("the closure evaluates");
    let callee = host
        .eval_source_for_value(
            &format!(
                r#"(lambda (arg) {CHURN} (let ((got {read})) (if (equal? got "alive") #t (error "read" got))))"#
            ),
            &mut NullHost,
        )
        .expect("the callee evaluates");
    let call = crate::ScriptCall::new(Callback::of_user(callee), vec![arg(closure)]);

    let result = host.run_script_calls(vec![call], &mut NullHost);

    assert!(result.is_ok(), "{result:?}");
}

#[test]
fn a_held_argument_stays_rooted_until_the_call_returns() {
    queued_closure_reads_its_box(crate::ScriptValue::Held, "(arg)");
}

#[test]
fn a_held_value_inside_a_pair_stays_rooted_until_the_call_returns() {
    queued_closure_reads_its_box(
        |closure| {
            crate::ScriptValue::Pair(
                Box::new(crate::ScriptValue::Held(closure)),
                Box::new(crate::ScriptValue::Int(0)),
            )
        },
        "((car arg))",
    );
}

#[test]
fn a_test_reads_structural_values_back_as_data() {
    use crate::ScriptValue;

    let mut engine = Engine::new();
    let read =
        Rooted::new(last_value(&mut engine, r#"(list 1 #\a "s" #f (list))"#)).read_for_test();

    assert_eq!(
        read,
        ScriptValue::List(vec![
            ScriptValue::Int(1),
            ScriptValue::Char('a'),
            ScriptValue::String("s".to_owned()),
            ScriptValue::Bool(false),
            ScriptValue::List(Vec::new()),
        ])
    );
}

#[test]
fn a_test_reads_a_closure_or_void_back_as_held() {
    let mut engine = Engine::new();
    for source in ["(lambda () 1)", "(if #f #f)"] {
        let rooted = Rooted::new(last_value(&mut engine, source));
        assert!(
            matches!(rooted.read_for_test(), crate::ScriptValue::Held(held) if held == rooted),
            "{source}"
        );
    }
}

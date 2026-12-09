use super::*;

/// A root of a list, made in a fresh interpreter.
fn script_root() -> Rooted {
    let mut interpreter = hume_scheme::Interpreter::new();
    let list = interpreter.make_rooted(|heap| heap.alloc_list(&[hume_scheme::Value::Fixnum(1)]));
    Rooted::from_scheme(list)
}

#[test]
fn a_stand_in_reads_back_as_the_data_it_was_made_from() {
    let data = ScriptValue::List(vec![ScriptValue::Int(1), ScriptValue::String("a".into())]);
    assert_eq!(Rooted::for_test(data.clone()).read_for_test(), data);
    assert_eq!(Rooted::for_test(data.clone()), Rooted::for_test(data));
}

#[test]
#[should_panic(expected = "a test's stand-in value has no root")]
fn a_stand_in_has_no_root() {
    Rooted::for_test(ScriptValue::Int(1)).scheme();
}

#[test]
#[should_panic(expected = "a script's value is read through its host")]
fn reading_a_script_value_without_its_host_panics() {
    script_root().read_for_test();
}

#[test]
fn a_script_value_has_a_debug_text_without_its_heap() {
    assert_eq!(format!("{:?}", script_root()), "Rooted(<script value>)");
}

#[test]
#[should_panic(expected = "a script's value is compared through its host")]
fn comparing_a_script_value_panics() {
    let _ = script_root() == Rooted::for_test(ScriptValue::Int(1));
}

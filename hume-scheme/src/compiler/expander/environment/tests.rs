use super::*;
use crate::testing::as_fixnum;

/// An interaction environment that imports the core forms and the
/// auxiliary keywords and nothing else.
fn syntax_only(heap: &mut Heap) -> Environment {
    let standard = heap.alloc_environment(Environment::standard([]));
    Environment::interaction(standard, heap)
}

#[test]
fn a_definition_of_syntax_takes_effect_when_its_location_holds_a_value() {
    let mut locations = Locations::default();
    let mut environment = syntax_only(&mut Heap::default());
    let mut effects = Effects::default();
    let slot = effects
        .define_target(&environment, Symbol::IF, &mut locations)
        .unwrap_or_else(|_| panic!("an interaction environment binds any name"));
    assert_eq!(locations.live(), 1);
    assert!(matches!(
        environment.get(Symbol::IF, &locations),
        Meaning::Bound(Bound {
            binding: Binding::Core(Core::If),
            ..
        })
    ));
    environment.commit(effects);
    assert!(matches!(
        environment.get(Symbol::IF, &locations),
        Meaning::Bound(Bound {
            binding: Binding::Core(Core::If),
            ..
        })
    ));
    locations.assign(slot, Value::Fixnum(1));
    assert!(matches!(
        environment.get(Symbol::IF, &locations),
        Meaning::Bound(Bound { binding: Binding::Variable(variable), .. }) if variable == slot
    ));
}

#[test]
fn a_referenced_name_stays_unbound_until_defined() {
    let mut locations = Locations::default();
    let mut heap = Heap::default();
    let mut environment = syntax_only(&mut heap);
    let name = heap.intern("x");
    let slot = environment.reference(name, &mut locations);
    assert!(matches!(
        environment.get(name, &locations),
        Meaning::Unbound(Some(location)) if location == slot
    ));
    locations.assign(slot, Value::Fixnum(1));
    assert!(matches!(
        environment.get(name, &locations),
        Meaning::Bound(Bound { binding: Binding::Variable(variable), .. }) if variable == slot
    ));
}

#[test]
fn an_embedder_binding_reuses_an_own_variable_and_replaces_syntax() {
    let mut locations = Locations::default();
    let mut heap = Heap::default();
    let mut environment = syntax_only(&mut heap);
    let name = heap.intern("x");
    environment.bind(name, Value::Fixnum(1), &mut locations);
    let Meaning::Bound(Bound {
        binding: Binding::Variable(first),
        ..
    }) = environment.get(name, &locations)
    else {
        panic!("x is a variable");
    };
    environment.bind(name, Value::Fixnum(2), &mut locations);
    assert!(matches!(
        environment.get(name, &locations),
        Meaning::Bound(Bound { binding: Binding::Variable(variable), .. }) if variable == first
    ));
    assert_eq!(locations.get(first).copied().map(as_fixnum), Some(2));

    environment.bind(Symbol::IF, Value::Fixnum(3), &mut locations);
    let Meaning::Bound(Bound {
        binding: Binding::Variable(slot),
        ..
    }) = environment.get(Symbol::IF, &locations)
    else {
        panic!("if is a variable");
    };
    assert_eq!(locations.get(slot).copied().map(as_fixnum), Some(3));
}

#[test]
fn a_constant_variable_is_not_assignable() {
    let mut locations = Locations::default();
    let mut heap = Heap::default();
    let (standard_name, provided_name) = (heap.intern("x"), heap.intern("y"));
    let standard_slot = locations.constant(standard_name, Value::Fixnum(1));
    locations.close_standard();
    let provided_slot = locations.constant(provided_name, Value::Fixnum(2));
    let standard = Environment::standard([(standard_name, standard_slot)]);
    let provided = Environment::provided([(provided_name, provided_slot)], []);
    for (environment, name, slot) in [
        (standard, standard_name, standard_slot),
        (provided, provided_name, provided_slot),
    ] {
        assert!(matches!(
            environment.get(name, &locations),
            Meaning::Bound(Bound {
                binding: Binding::Variable(variable),
                assignable: false,
            }) if variable == slot
        ));
    }
}

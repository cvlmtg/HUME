use super::*;
use crate::testing::as_fixnum;

/// An interaction environment that imports the core forms and the
/// auxiliary keywords and nothing else.
fn syntax_only(heap: &mut Heap) -> Environment {
    let standard = heap.alloc_environment(Environment::standard([]));
    Environment::interaction(standard, &[], heap)
}

#[test]
fn a_definition_of_syntax_takes_effect_when_its_location_holds_a_value() {
    let mut locations = Locations::default();
    let mut environment = syntax_only(&mut Heap::default());
    let mut effects = Effects::default();
    let Target { slot, read } = effects
        .define_target(&environment, Symbol::IF, &mut locations)
        .unwrap_or_else(|_| panic!("an interaction environment binds any name"));
    assert!(!read);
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
                hold: Hold::Fixed,
            }) if variable == slot
        ));
    }
}

/// An interaction environment of `heap` that imports `name` from a library
/// that binds it to a location `mint` gives, with that location.
fn importing(
    heap: &mut Heap,
    locations: &mut Locations,
    name: Symbol,
    mint: fn(&mut Locations, Symbol, Value) -> GlobalSlot,
) -> (Environment, GlobalSlot) {
    let import = mint(locations, name, Value::Fixnum(1));
    let library = Environment::provided([(name, import)], []);
    let export = library
        .export(name, locations)
        .expect("the library binds the name");
    let library = heap.alloc_environment(library);
    let mut environment = syntax_only(heap);
    environment
        .import_all(library, [(name, export)])
        .unwrap_or_else(|_| panic!("an interaction environment imports any name"));
    (environment, import)
}

#[test]
fn an_embedder_binding_assigns_the_location_procedures_read_a_constant_import_at() {
    let mut locations = Locations::default();
    let mut heap = Heap::default();
    let name = heap.intern("x");
    let (mut environment, import) = importing(&mut heap, &mut locations, name, Locations::constant);
    let mut effects = Effects::default();
    let own = effects.read(name, import, &mut locations);
    assert_ne!(own, import);
    assert_eq!(locations.get(own).copied().map(as_fixnum), Some(1));
    environment.commit(effects);
    assert!(matches!(
        environment.get(name, &locations),
        Meaning::Bound(Bound {
            binding: Binding::Variable(variable),
            hold: Hold::Imported(Reads::Own(read)),
        }) if variable == import && read == own
    ));

    environment.bind(name, Value::Fixnum(2), &mut locations);
    assert!(matches!(
        environment.get(name, &locations),
        Meaning::Bound(Bound {
            binding: Binding::Variable(variable),
            hold: Hold::Own,
        }) if variable == own
    ));
    assert_eq!(locations.get(own).copied().map(as_fixnum), Some(2));
    assert_eq!(locations.get(import).copied().map(as_fixnum), Some(1));
}

#[test]
#[should_panic(expected = "an embedder binds an import that procedures read")]
fn an_embedder_binding_of_an_import_procedures_read_in_place_panics() {
    let mut locations = Locations::default();
    let mut heap = Heap::default();
    let name = heap.intern("x");
    let (mut environment, import) = importing(&mut heap, &mut locations, name, Locations::bound);
    let mut effects = Effects::default();
    assert_eq!(effects.read(name, import, &mut locations), import);
    environment.commit(effects);
    environment.bind(name, Value::Fixnum(2), &mut locations);
}

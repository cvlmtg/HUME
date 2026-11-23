use super::*;
use crate::symbol::SymbolTable;
use crate::testing::as_fixnum;

/// An environment that binds the core forms and the auxiliary keywords and
/// nothing else, with the locations it is given.
fn syntax_only(locations: &mut Locations) -> Environment {
    Environment::interaction(&Environment::standard([]), locations)
}

#[test]
fn a_definition_of_syntax_takes_effect_when_its_location_holds_a_value() {
    let mut locations = Locations::default();
    let mut environment = syntax_only(&mut locations);
    let slot = environment
        .define_target(Symbol::IF, &mut locations)
        .unwrap_or_else(|_| panic!("an interaction environment binds any name"));
    assert_eq!(locations.live(), 1);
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
    let mut environment = syntax_only(&mut locations);
    let name = SymbolTable::default().intern("x");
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
    let mut environment = syntax_only(&mut locations);
    let name = SymbolTable::default().intern("x");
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
    assert_eq!(locations.get(first).map(as_fixnum), Some(2));

    environment.bind(Symbol::IF, Value::Fixnum(3), &mut locations);
    let Meaning::Bound(Bound {
        binding: Binding::Variable(slot),
        ..
    }) = environment.get(Symbol::IF, &locations)
    else {
        panic!("if is a variable");
    };
    assert_eq!(locations.get(slot).map(as_fixnum), Some(3));
}

#[test]
fn a_standard_variable_is_not_assignable() {
    let mut locations = Locations::default();
    let name = SymbolTable::default().intern("x");
    let slot = locations.mint(name);
    locations.assign(slot, Value::Fixnum(1));
    locations.close_standard();
    let standard = Environment::standard([(name, slot)]);
    assert!(matches!(
        standard.get(name, &locations),
        Meaning::Bound(Bound {
            binding: Binding::Variable(variable),
            assignable: false,
        }) if variable == slot
    ));
}

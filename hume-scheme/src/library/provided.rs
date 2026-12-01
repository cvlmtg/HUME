//! The libraries this crate provides besides the standard ones, each by the
//! procedures and syntax keywords it exports, the one place each list is
//! written. Their bindings live in one sealed environment, which the crate
//! builds when the first of them is imported.

use rustc_hash::FxHashSet;

use super::LibraryNamePart;
use crate::builtin::Builtin;
use crate::comparators;
use crate::compiler::Environment;
use crate::heap::{EnvironmentHandle, Heap};
use crate::symbol::Symbol;
use crate::value::Value;

/// One member of the name of a provided library.
enum Member {
    Identifier(&'static str),
    Integer(u64),
}

impl Member {
    fn is(&self, part: &LibraryNamePart) -> bool {
        match (self, part) {
            (Self::Identifier(member), LibraryNamePart::Identifier(part)) => *member == &**part,
            (Self::Integer(member), LibraryNamePart::Integer(part)) => member == part,
            _ => false,
        }
    }
}

/// A provided library: its name, the tables of procedures it exports and
/// the keywords of the syntax it exports. A procedure two libraries export
/// is a row of a table both list, so both export one binding.
pub(super) struct ProvidedLibrary {
    name: &'static [Member],
    tables: &'static [&'static [Builtin]],
    syntax: &'static [Symbol],
}

impl ProvidedLibrary {
    /// The name of each procedure and each syntax keyword the library
    /// exports.
    pub(super) fn exports(&self) -> impl Iterator<Item = &'static str> {
        let procedures = self
            .tables
            .iter()
            .flat_map(|table| table.iter().map(Builtin::name));
        procedures.chain(self.syntax.iter().map(|keyword| keyword.predefined_name()))
    }
}

const SRFI: Member = Member::Identifier("srfi");

const LIBRARIES: &[ProvidedLibrary] = &[ProvidedLibrary {
    name: &[SRFI, Member::Integer(128)],
    tables: &[
        comparators::IS_COMPARATOR,
        comparators::PROCEDURES,
        comparators::hash::PROCEDURES,
    ],
    syntax: &[Symbol::HASH_BOUND, Symbol::HASH_SALT, Symbol::COMPARATOR_IF],
}];

/// The provided library named `name`, if there is one.
pub(super) fn find(name: &[LibraryNamePart]) -> Option<&'static ProvidedLibrary> {
    LIBRARIES.iter().find(|library| {
        library.name.len() == name.len()
            && library
                .name
                .iter()
                .zip(name)
                .all(|(member, part)| member.is(part))
    })
}

/// A new sealed environment that binds every procedure of every provided
/// library, each in a location of its own, minted after the standard
/// environment's, so a call through one is an ordinary call, and every
/// syntax keyword. A name that several libraries list is bound once.
pub(super) fn environment(heap: &mut Heap) -> EnvironmentHandle {
    let mut bound = FxHashSet::default();
    let mut variables = Vec::new();
    for builtin in LIBRARIES
        .iter()
        .flat_map(|library| library.tables)
        .flat_map(|table| table.iter())
    {
        if !bound.insert(builtin.name()) {
            continue;
        }
        let (name, native) = builtin.alloc(heap);
        let slot = heap.locations_mut().bound(name, Value::Native(native));
        variables.push((name, slot));
    }
    let mut keywords = FxHashSet::default();
    let syntax = LIBRARIES
        .iter()
        .flat_map(|library| library.syntax)
        .filter(|&&keyword| keywords.insert(keyword))
        .copied()
        .collect::<Vec<_>>();
    heap.alloc_environment(Environment::provided(variables, syntax))
}

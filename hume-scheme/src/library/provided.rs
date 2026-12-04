//! The libraries this crate provides besides the standard ones, each by the
//! procedures and syntax keywords it exports, the one place each list is
//! written. Their bindings live in one sealed environment, which the crate
//! builds when the first of them is imported.

use rustc_hash::FxHashSet;

use super::LibraryNamePart;
use crate::boxes;
use crate::builtin::{Builtin, Variable, located};
use crate::comparators;
use crate::compiler::{Environment, SRFI_128_SYNTAX};
use crate::heap::{EnvironmentHandle, Heap};
use crate::maps;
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

/// A provided library: its name, the tables of procedures it exports, the
/// variables it exports and the keywords of the syntax it exports. A
/// procedure two libraries export is a row of a table both list, so both
/// export one binding.
pub(super) struct ProvidedLibrary {
    name: &'static [Member],
    tables: &'static [&'static [Builtin]],
    variables: &'static [Variable],
    syntax: &'static [Symbol],
}

impl ProvidedLibrary {
    /// The name of each procedure, each variable and each syntax keyword
    /// the library exports.
    pub(super) fn exports(&self) -> impl Iterator<Item = &'static str> {
        let procedures = self
            .tables
            .iter()
            .flat_map(|table| table.iter().map(Builtin::name));
        let variables = self.variables.iter().map(Variable::name);
        procedures
            .chain(variables)
            .chain(self.syntax.iter().map(|keyword| keyword.predefined_name()))
    }
}

const SRFI: Member = Member::Identifier("srfi");

const LIBRARIES: &[ProvidedLibrary] = &[
    ProvidedLibrary {
        name: &[SRFI, Member::Integer(128)],
        tables: &[
            comparators::IS_COMPARATOR,
            comparators::PROCEDURES,
            comparators::hash::PROCEDURES,
        ],
        variables: &[],
        syntax: SRFI_128_SYNTAX,
    },
    ProvidedLibrary {
        name: &[SRFI, Member::Integer(146)],
        tables: &[
            comparators::IS_COMPARATOR,
            maps::MAPPING_READS,
            maps::PROCEDURES,
            maps::update::MAPPING_PROCEDURES,
            maps::update::PROCEDURES,
            maps::update::RANGES,
            maps::modify::MAPPING_PROCEDURES,
            maps::catenate::PROCEDURES,
            maps::iterate::MAPPING_PROCEDURES,
            maps::iterate::PROCEDURES,
            maps::unfold::MAPPING_PROCEDURES,
            maps::unfold::PROCEDURES,
            maps::search::MAPPING_PROCEDURES,
            maps::relate::MAPPING_PROCEDURES,
            maps::comparator::MAPPING_PROCEDURES,
        ],
        variables: maps::comparator::MAPPING_VARIABLES,
        syntax: &[],
    },
    ProvidedLibrary {
        name: &[SRFI, Member::Integer(146), Member::Identifier("hash")],
        tables: &[
            comparators::IS_COMPARATOR,
            maps::HASHMAP_READS,
            maps::update::HASHMAP_PROCEDURES,
            maps::modify::HASHMAP_PROCEDURES,
            maps::iterate::HASHMAP_PROCEDURES,
            maps::unfold::HASHMAP_PROCEDURES,
            maps::search::HASHMAP_PROCEDURES,
            maps::relate::HASHMAP_PROCEDURES,
            maps::comparator::HASHMAP_PROCEDURES,
        ],
        variables: maps::comparator::HASHMAP_VARIABLES,
        syntax: &[],
    },
    ProvidedLibrary {
        name: &[SRFI, Member::Integer(113)],
        tables: &[
            maps::SET_READS,
            maps::BAG_READS,
            maps::bags::PROCEDURES,
            maps::update::SET_PROCEDURES,
            maps::update::BAG_PROCEDURES,
            maps::update::BAG_COUNTS,
            maps::iterate::SET_PROCEDURES,
            maps::iterate::BAG_PROCEDURES,
            maps::iterate::BAG_UNIQUE,
            maps::unfold::SET_PROCEDURES,
            maps::unfold::BAG_PROCEDURES,
            maps::search::SET_PROCEDURES,
            maps::search::BAG_PROCEDURES,
            maps::relate::SET_PROCEDURES,
            maps::relate::BAG_PROCEDURES,
            maps::relate::BAG_SUMS,
        ],
        variables: maps::comparator::VARIABLES,
        syntax: &[],
    },
    ProvidedLibrary {
        name: &[SRFI, Member::Integer(111)],
        tables: &[boxes::PROCEDURES],
        variables: &[],
        syntax: &[],
    },
];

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

/// A new sealed environment that binds every procedure and variable of every
/// provided library, each in a location of its own, minted after the
/// standard environment's, so a call through one is an ordinary call, and
/// every syntax keyword. A name that several libraries list is bound once.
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
        variables.push(located(heap, name, Value::Native(native)));
    }
    for variable in LIBRARIES.iter().flat_map(|library| library.variables) {
        if !bound.insert(variable.name()) {
            continue;
        }
        let (name, value) = variable.alloc(heap);
        variables.push(located(heap, name, value));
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

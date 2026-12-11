//! The libraries this crate provides besides the standard ones, each by the
//! procedures and syntax keywords it exports, the one place each list is
//! written. Their bindings live in one sealed environment, which the crate
//! builds when the first of them is imported.

use rustc_hash::FxHashSet;

use super::LibraryNamePart;
use super::standard;
use crate::boxes;
use crate::builtin::{Builtin, Variable, located};
use crate::comparators;
use crate::compiler::{Environment, SRFI_128_SYNTAX};
use crate::heap::{EnvironmentHandle, Heap};
use crate::lists;
use crate::maps;
use crate::sorting;
use crate::strings;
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

    fn part(&self) -> LibraryNamePart {
        match *self {
            Self::Identifier(member) => LibraryNamePart::Identifier(member.into()),
            Self::Integer(member) => LibraryNamePart::Integer(member),
        }
    }
}

/// A provided library: its name, the feature identifier that names it, the
/// names it exports as the standard environment's bindings, the tables of
/// procedures it exports, the variables it exports and the keywords of the
/// syntax it exports. A procedure two provided libraries export is a row of
/// a table both list, so both export one binding; a procedure a provided
/// library shares with the standard libraries is a name of `standard`, in
/// no table, so one identifier has one binding in every library that
/// exports it.
pub(super) struct ProvidedLibrary {
    name: &'static [Member],
    /// R7RS Appendix B's identifier of the SRFI, which two libraries of
    /// one SRFI share.
    feature: &'static str,
    standard: &'static [&'static [&'static str]],
    tables: &'static [&'static [Builtin]],
    variables: &'static [Variable],
    syntax: &'static [Symbol],
}

impl ProvidedLibrary {
    /// The names the library exports as the standard environment's
    /// bindings, in the name lists of the standard libraries it shares them
    /// with.
    pub(super) fn standard(&self) -> impl Iterator<Item = &'static str> {
        self.standard.iter().flat_map(|names| names.iter().copied())
    }

    /// The name of each procedure, each variable and each syntax keyword the
    /// provided environment binds for the library.
    pub(super) fn provided(&self) -> impl Iterator<Item = &'static str> {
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

/// The names `(srfi 152)` shares with the standard libraries.
const SRFI_152_STANDARD: &[&str] = &[
    "string?",
    "make-string",
    "string",
    "string->vector",
    "string->list",
    "vector->string",
    "list->string",
    "string-length",
    "string-ref",
    "substring",
    "string-copy",
    "string=?",
    "string<?",
    "string>?",
    "string<=?",
    "string>=?",
    "string-ci=?",
    "string-ci<?",
    "string-ci>?",
    "string-ci<=?",
    "string-ci>=?",
    "string-append",
    "string-map",
    "string-for-each",
    "read-string",
    "write-string",
    "string-set!",
    "string-fill!",
    "string-copy!",
];

/// The names `(srfi 1)` shares with `(scheme base)`.
const SRFI_1_BASE: &[&str] = &[
    "cons",
    "list",
    "make-list",
    "list-copy",
    "pair?",
    "null?",
    "car",
    "cdr",
    "caar",
    "cadr",
    "cdar",
    "cddr",
    "list-ref",
    "length",
    "append",
    "reverse",
    "map",
    "for-each",
    "member",
    "memq",
    "memv",
    "assoc",
    "assq",
    "assv",
    "set-car!",
    "set-cdr!",
];

const SRFI: Member = Member::Identifier("srfi");

const LIBRARIES: &[ProvidedLibrary] = &[
    ProvidedLibrary {
        name: &[SRFI, Member::Integer(128)],
        feature: "srfi-128",
        standard: &[],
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
        feature: "srfi-146",
        standard: &[],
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
        feature: "srfi-146",
        standard: &[],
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
        feature: "srfi-113",
        standard: &[],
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
        feature: "srfi-111",
        standard: &[],
        tables: &[boxes::PROCEDURES],
        variables: &[],
        syntax: &[],
    },
    ProvidedLibrary {
        name: &[SRFI, Member::Integer(1)],
        feature: "srfi-1",
        standard: &[SRFI_1_BASE, standard::CXR],
        tables: &[
            lists::shape::PROCEDURES,
            lists::parts::PROCEDURES,
            lists::build::PROCEDURES,
            lists::fold::PROCEDURES,
            lists::unfold::PROCEDURES,
            lists::map::PROCEDURES,
            lists::select::PROCEDURES,
            lists::search::SCANS,
            lists::search::PROBES,
            lists::delete::PROCEDURES,
            lists::equal::PROCEDURES,
            lists::set::PROCEDURES,
        ],
        variables: &[],
        syntax: &[],
    },
    ProvidedLibrary {
        name: &[SRFI, Member::Integer(132)],
        feature: "srfi-132",
        standard: &[],
        tables: &[sorting::PROCEDURES],
        variables: &[],
        syntax: &[],
    },
    ProvidedLibrary {
        name: &[SRFI, Member::Integer(152)],
        feature: "srfi-152",
        standard: &[SRFI_152_STANDARD],
        tables: &[
            strings::slice::PROCEDURES,
            strings::affix::PROCEDURES,
            strings::search::PROCEDURES,
            strings::concat::PROCEDURES,
            strings::split::PROCEDURES,
            strings::scan::PROCEDURES,
            strings::build::PROCEDURES,
        ],
        variables: &[],
        syntax: &[],
    },
];

/// The name of each library the crate provides besides the standard ones,
/// in the order of the table that lists them, for an embedder that imports
/// them all.
pub fn provided_libraries() -> impl Iterator<Item = Box<[LibraryNamePart]>> {
    LIBRARIES
        .iter()
        .map(|library| library.name.iter().map(Member::part).collect())
}

/// The feature identifier of each provided library, once per library, so
/// once or more per identifier.
pub(crate) fn features() -> impl Iterator<Item = &'static str> {
    LIBRARIES.iter().map(|library| library.feature)
}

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

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::testing::top_level;

    #[test]
    fn no_name_a_provided_library_owns_is_bound_in_the_standard_environment() {
        let (heap, _) = top_level();
        let bound: BTreeSet<&str> = heap
            .environment(heap.standard())
            .names()
            .map(|name| heap.symbol_name(name))
            .collect();
        let shared: Vec<&str> = LIBRARIES
            .iter()
            .flat_map(ProvidedLibrary::provided)
            .filter(|name| bound.contains(name))
            .collect();
        assert_eq!(shared, Vec::<&str>::new());
    }
}

//! The `define-library` form and its declarations. R7RS §5.6.1:
//! "(define-library ⟨library name⟩ ⟨library declaration⟩ ...)". Each
//! declaration is parsed into what loading the library does with it; the
//! errors carry no location, since the library frame places the item it
//! processes.

use std::vec;

use super::{LibraryName, import_declaration};
use crate::compiler::{CondExpandRefusal, Origin, select_declarations};
use crate::error::{Error, Location};
use crate::heap::{Heap, StringHandle};
use crate::lists::elements;
use crate::symbol::Symbol;
use crate::toplevel::{TopLevel, filenames};
use crate::value::Value;

/// What a library declaration has loading do.
pub(crate) enum Declaration {
    /// `import`: its import sets, each with where it is.
    Import(Vec<(Value, Location)>),
    /// `export`: each binding by the identifier that names it in the
    /// library, with the name it is exported under.
    Export(Vec<(Symbol, Symbol)>),
    /// `begin`: forms of the library's body.
    Body(vec::IntoIter<Value>),
    /// `cond-expand`: the declarations of the clause it selects.
    Declarations(vec::IntoIter<Value>),
    /// `include`, `include-ci` and `include-library-declarations`: the
    /// files it names.
    Include(Included, vec::IntoIter<StringHandle>),
}

/// What an include declaration stands for.
#[derive(Clone, Copy)]
pub(crate) enum Included {
    /// `include` and `include-ci`: body forms, read folded when `fold_case`.
    Body { fold_case: bool },
    /// `include-library-declarations`: declarations.
    Declarations,
}

impl Declaration {
    /// The declaration `item` is, an item of a library read from `origin`.
    /// An import declaration is parsed as one at top level, so its errors
    /// are its own. Any other datum that is no declaration is `malformed
    /// define-library`, and a `cond-expand` none of whose clauses holds is
    /// `no matching cond-expand clause`.
    pub(crate) fn parse(
        heap: &mut Heap,
        item: Value,
        origin: Origin,
        top: &mut TopLevel,
    ) -> Result<Self, Error> {
        if let Some(sets) = import_declaration(heap, item, origin, top)? {
            return Ok(Self::Import(sets));
        }
        let malformed = || Error::malformed_define_library(item);
        let mut parts = elements(heap, item).map_err(|_| malformed())?.into_iter();
        let included = match parts.next() {
            Some(Value::Symbol(Symbol::EXPORT)) => {
                let specs = parts.map(|spec| export_spec(heap, spec).ok_or_else(malformed));
                return specs.collect::<Result<_, _>>().map(Self::Export);
            }
            Some(Value::Symbol(Symbol::BEGIN)) => return Ok(Self::Body(parts)),
            Some(Value::Symbol(Symbol::COND_EXPAND)) => {
                let Value::Pair(pair) = item else {
                    unreachable!("a declaration with a head is a pair");
                };
                let clauses = heap.cdr(pair);
                let selected =
                    select_declarations(heap, &mut top.libraries, clauses).map_err(|refusal| {
                        match refusal {
                            CondExpandRefusal::Malformed => malformed(),
                            CondExpandRefusal::NoClause => Error::no_cond_expand_clause(item),
                        }
                    })?;
                let declarations = elements(heap, selected).map_err(|_| malformed())?;
                return Ok(Self::Declarations(declarations.into_iter()));
            }
            Some(Value::Symbol(Symbol::INCLUDE)) => Included::Body { fold_case: false },
            Some(Value::Symbol(Symbol::INCLUDE_CI)) => Included::Body { fold_case: true },
            Some(Value::Symbol(Symbol::INCLUDE_LIBRARY_DECLARATIONS)) => Included::Declarations,
            _ => return Err(malformed()),
        };
        let files = filenames(parts).ok_or_else(malformed)?;
        Ok(Self::Include(included, files.into_iter()))
    }
}

/// The name, as it is written, and the declarations of `form`, the datum
/// of the source of the library `name`. A datum that is no `define-library`
/// of `name` is `library source does not define it`, and a `define-library`
/// whose name or declarations are not well formed is `malformed
/// define-library`.
pub(crate) fn define_library(
    heap: &Heap,
    form: Value,
    name: &LibraryName,
) -> Result<(Value, vec::IntoIter<Value>), Error> {
    let not_it = || Error::library_source_does_not_define(name.datum());
    let Value::Pair(pair) = form else {
        return Err(not_it());
    };
    let Value::Symbol(Symbol::DEFINE_LIBRARY) = heap.car(pair) else {
        return Err(not_it());
    };
    let malformed = || Error::malformed_define_library(form);
    let mut parts = elements(heap, form).map_err(|_| malformed())?.into_iter();
    parts.next();
    let declared = parts.next().ok_or_else(malformed)?;
    let parsed = LibraryName::parse(heap, declared).ok_or_else(malformed)?;
    if parsed != *name {
        return Err(not_it());
    }
    Ok((declared, parts))
}

/// The binding an export spec exports, by the identifier that names it in
/// the library, and the name it exports it under; `None` when `spec` is no
/// export spec.
fn export_spec(heap: &Heap, spec: Value) -> Option<(Symbol, Symbol)> {
    if let Value::Symbol(name) = spec {
        return Some((name, name));
    }
    match elements(heap, spec).ok()?.as_slice() {
        &[
            Value::Symbol(Symbol::RENAME),
            Value::Symbol(internal),
            Value::Symbol(external),
        ] => Some((internal, external)),
        _ => None,
    }
}

//! `cond-expand`, `include` and `include-ci`. Each rewrites, in one step,
//! to a `begin` of the forms it stands for, so at the top level they
//! define globals, in a body they splice into its definitions, and
//! anywhere else they are a sequence.

use std::hash::{Hash, Hasher};
use std::ptr;
use std::rc::Rc;

use super::derived::sequence;
use super::stx::{OpenObjects, ProperRest, Stx};
use super::{Expander, Site, Spans};
use crate::error::{Error, Span};
use crate::features::FEATURES;
use crate::heap::{Heap, HeapRef, StringHandle};
use crate::library::{Libraries, LibraryName};
use crate::symbol::{Symbol, SymbolTable};
use crate::toplevel::{Reading, filenames, read_data};
use crate::value::Value;

/// R7RS §4.2.1: "(cond-expand ⟨ce-clause1⟩ ⟨ce-clause2⟩ ...)": "A
/// cond-expand is then expanded by evaluating the ⟨feature requirement⟩s
/// of successive ⟨ce-clause⟩s in order until one of them returns #t. When a
/// true clause is found, the corresponding ⟨expression⟩s are expanded to a
/// begin, and the remaining clauses are ignored. If none of the ⟨feature
/// requirement⟩s evaluate to #t, then if there is an else clause, its
/// ⟨expression⟩s are included. Otherwise, the behavior of the cond-expand
/// is unspecified." Here that behavior is an error.
pub(super) fn cond_expand(
    expander: &mut Expander<'_>,
    site: &Site,
    operands: ProperRest,
) -> Result<Stx, Error> {
    let libraries = &mut expander.top.libraries;
    match select_clause(expander.heap, expander.symbols, libraries, operands.list()) {
        Err(Refusal::Malformed) => Err(expander.malformed(site)),
        Err(Refusal::NoClause) => {
            let (form, location) = expander.report(site);
            Err(Error::no_cond_expand_clause(form).traced(vec![location]))
        }
        Ok(body) => Ok(sequence(body)),
    }
}

/// R7RS §4.1.7: "(include ⟨string1⟩ ⟨string2⟩ ...)".
pub(super) fn include(
    expander: &mut Expander<'_>,
    site: &Site,
    operands: ProperRest,
) -> Result<Stx, Error> {
    include_files(expander, site, &operands, false)
}

/// R7RS §4.1.7: "include-ci reads each file as if it began with the
/// #!fold-case directive."
pub(super) fn include_ci(
    expander: &mut Expander<'_>,
    site: &Site,
    operands: ProperRest,
) -> Result<Stx, Error> {
    include_files(expander, site, &operands, true)
}

/// R7RS §4.1.7: "Both include and include-ci take one or more filenames
/// expressed as string literals, apply an implementation-specific
/// algorithm to find corresponding files, read the contents of the files
/// in the specified order as if by repeated applications of read, and
/// effectively replace the include or include-ci expression with a begin
/// expression containing what was read from the files." The algorithm is
/// the embedder's include resolver, which is told the name of the source
/// the include is in.
fn include_files(
    expander: &mut Expander<'_>,
    site: &Site,
    operands: &ProperRest,
    fold_case: bool,
) -> Result<Stx, Error> {
    let heap = &*expander.heap;
    let items = operands
        .list()
        .spine(heap)
        .map(|element| match element.stx {
            Stx::Datum(value) => value,
            Stx::Identifier(_) | Stx::List(_) | Stx::Vector(_) => Value::Unspecified,
        });
    let Some(filenames) = filenames(items) else {
        return Err(expander.malformed(site));
    };
    let mut forms = Vec::new();
    for filename in filenames {
        expander.read_file(site, filename, fold_case, &mut forms)?;
    }
    Ok(sequence(ProperRest::of(forms)))
}

/// The declarations of the first clause of the `cond-expand` declaration of
/// a library whose clauses are the list `clauses`, as a list, as
/// [`select_clause`] selects it.
pub(crate) fn select_declarations(
    heap: &mut Heap,
    symbols: &SymbolTable,
    libraries: &mut Libraries,
    clauses: Value,
) -> Result<Value, Refusal> {
    let body = select_clause(heap, symbols, libraries, &Stx::of(clauses))?;
    Ok(body.list().to_datum(heap))
}

/// Why a `cond-expand` selects no clause.
pub(crate) enum Refusal {
    /// A clause or a requirement up to the true one is not well formed.
    Malformed,
    /// No requirement holds.
    NoClause,
}

/// The body of the first clause of `clauses`, the clauses of a
/// `cond-expand`, whose requirement holds. A clause whose requirement is
/// `else` holds. R7RS §4.2.1 gives `else`, `and`, `or`, `not` and
/// `library` as words of the requirement grammar, so they are read by
/// name, as a feature identifier is, whatever binds them where the
/// `cond-expand` is.
pub(crate) fn select_clause(
    heap: &mut Heap,
    symbols: &SymbolTable,
    libraries: &mut Libraries,
    clauses: &Stx,
) -> Result<ProperRest, Refusal> {
    let clauses: Vec<Stx> = clauses.spine(heap).map(|clause| clause.stx).collect();
    for clause in clauses {
        let parts = clause
            .proper_rest(heap)
            .and_then(|clause| clause.split_first(heap));
        let (requirement, body) = parts.ok_or(Refusal::Malformed)?;
        let is_else = requirement
            .identifier()
            .is_some_and(|identifier| identifier.plain() == Symbol::ELSE);
        if is_else
            || requirement_holds(heap, symbols, libraries, &requirement)
                .ok_or(Refusal::Malformed)?
        {
            return Ok(body);
        }
    }
    Err(Refusal::NoClause)
}

/// Whether the feature requirement `requirement` holds, `None` when it
/// is not well formed. R7RS §4.2.1: "The value of a ⟨feature
/// requirement⟩ is determined by replacing each ⟨feature identifier⟩
/// and (library ⟨library name⟩) on the implementation's lists with #t,
/// and all other feature identifiers and library names with #f, then
/// evaluating the resulting expression as a Scheme boolean expression
/// under the normal interpretation of and, or, and not." A library is
/// on the list when an import of its name finds it.
fn requirement_holds(
    heap: &mut Heap,
    symbols: &SymbolTable,
    libraries: &mut Libraries,
    requirement: &Stx,
) -> Option<bool> {
    let mut steps = vec![Step::Evaluate(requirement.clone())];
    let mut values: Vec<bool> = Vec::new();
    // The requirements being evaluated, which a circular one meets
    // again.
    let mut open = OpenObjects::default();
    while let Some(step) = steps.pop() {
        match step {
            Step::Evaluate(requirement) => {
                if let Some(identifier) = requirement.identifier() {
                    let name = symbols.name(identifier.plain());
                    values.push(FEATURES.contains(&name));
                    continue;
                }
                let head = requirement.car(heap)?;
                let operands = requirement.cdr(heap)?;
                let count = operands.length_if_proper(heap)?;
                // R7RS §4.2.1 gives `and`, `or`, `not` and `library`
                // as tokens of the requirement grammar, so they are
                // read by name, as a feature identifier is.
                let operator = head.identifier()?.plain();
                if operator == Symbol::LIBRARY {
                    (count == 1).then_some(())?;
                    let name = operands.car(heap)?.to_datum(heap);
                    let name = LibraryName::parse(heap, symbols, name)?;
                    values.push(libraries.provides(&name));
                    continue;
                }
                let &(_, operator) = OPERATORS.iter().find(|&&(name, _)| name == operator)?;
                if matches!(operator, Operator::Not) && count != 1 {
                    return None;
                }
                let object = open.open(&requirement)?;
                steps.push(Step::Combine {
                    operator,
                    count,
                    object,
                });
                steps.extend(
                    operands
                        .spine(heap)
                        .map(|element| Step::Evaluate(element.stx)),
                );
            }
            Step::Combine {
                operator,
                count,
                object,
            } => {
                open.leave(object);
                let operands = values.split_off(values.len() - count);
                values.push(match operator {
                    Operator::And => operands.iter().all(|&value| value),
                    Operator::Or => operands.iter().any(|&value| value),
                    Operator::Not => !operands[0],
                });
            }
        }
    }
    values.pop()
}

/// What a requirement's evaluation has left to do.
enum Step {
    /// Evaluate the requirement.
    Evaluate(Stx),
    /// Combine the last `count` values, of the requirement `object`, with
    /// `operator`.
    Combine {
        operator: Operator,
        count: usize,
        object: Option<HeapRef>,
    },
}

#[derive(Clone, Copy)]
enum Operator {
    And,
    Or,
    Not,
}

/// Each operator of a feature requirement, with its name.
const OPERATORS: [(Symbol, Operator); 3] = [
    (Symbol::AND, Operator::And),
    (Symbol::OR, Operator::Or),
    (Symbol::NOT, Operator::Not),
];

/// A source an `include` read, by identity: each read of a file is a source
/// of its own.
pub(super) struct SourceRead(Rc<str>);

impl PartialEq for SourceRead {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for SourceRead {}

impl Hash for SourceRead {
    fn hash<H: Hasher>(&self, state: &mut H) {
        ptr::hash(Rc::as_ptr(&self.0), state);
    }
}

impl Expander<'_> {
    /// Reads every datum of the file `filename`, which the form at `site`
    /// includes, onto `forms`, and records the span of each pair it read
    /// under the name the resolver resolved the file to, which identifies
    /// it from then on. A file the resolver does not supply or the reader
    /// cannot read is an error, and so is the file the include is in or one
    /// an include read that file from, directly or not, whose expansion
    /// would never end.
    fn read_file(
        &mut self,
        site: &Site,
        filename: StringHandle,
        fold_case: bool,
        forms: &mut Vec<Stx>,
    ) -> Result<(), Error> {
        let including = match &site.span {
            Some(span) => Some(Rc::clone(&span.source)),
            None => self.spans.origin.source().cloned(),
        };
        let reading = including.map(|source| self.spans.reading(source));
        let found = self.top.find_include(self.heap, filename, reading.as_ref());
        let (resolved, text) = found.map_err(|error| error.traced(vec![self.location(site)]))?;
        let source: Rc<str> = Rc::from(resolved);
        let data = read_data(self.heap, self.symbols, &source, &text, fold_case).map_err(
            |mut error| {
                let mut backtrace = error.take_backtrace();
                backtrace.push(self.location(site));
                error.traced(backtrace)
            },
        )?;
        let inside = match &reading {
            Some(reading) => reading.enter(Rc::clone(&source)),
            None => Reading::root(Rc::clone(&source)),
        };
        self.spans
            .reads
            .insert(SourceRead(Rc::clone(&source)), inside);
        for (datum, spans) in data {
            self.spans
                .included
                .extend(spans.entries().map(|(object, range)| {
                    let span = Span {
                        source: Rc::clone(&source),
                        range: range.clone(),
                    };
                    (object, span)
                }));
            forms.push(Stx::of(datum));
        }
        Ok(())
    }
}

impl Spans<'_> {
    /// The file the forms of `source` were read from: the one an include of
    /// this expansion read, or a file no include read.
    fn reading(&self, source: Rc<str>) -> Reading {
        match self.reads.get(&SourceRead(Rc::clone(&source))) {
            Some(reading) => reading.clone(),
            None => Reading::root(source),
        }
    }
}

//! `cond-expand`, `include` and `include-ci`. Each rewrites, in one step,
//! to a `begin` of the forms it stands for, so at the top level they
//! define globals, in a body they splice into its definitions, and
//! anywhere else they are a sequence.

use std::hash::{Hash, Hasher};
use std::ptr;
use std::rc::Rc;

use super::derived::{list, operands, sequence};
use super::stx::{OpenObjects, Stx};
use super::{Expander, Site};
use crate::error::{Error, Span};
use crate::features::FEATURES;
use crate::heap::{HeapRef, StringHandle};
use crate::reader::Reader;
use crate::symbol::Symbol;
use crate::value::Value;

/// R7RS §4.2.1: "(cond-expand ⟨ce-clause1⟩ ⟨ce-clause2⟩ ...)": "A
/// cond-expand is then expanded by evaluating the ⟨feature requirement⟩s
/// of successive ⟨ce-clause⟩s in order until one of them returns #t. When a
/// true clause is found, the corresponding ⟨expression⟩s are expanded to a
/// begin, and the remaining clauses are ignored. If none of the ⟨feature
/// requirement⟩s evaluate to #t, then if there is an else clause, its
/// ⟨expression⟩s are included. Otherwise, the behavior of the cond-expand
/// is unspecified." Here that behavior is an error.
pub(super) fn cond_expand(expander: &mut Expander<'_>, site: &Site) -> Result<Stx, Error> {
    let clauses = operands(expander.heap, site);
    match expander.select_clause(&clauses) {
        None => Err(expander.malformed(site)),
        Some(None) => {
            let (form, location) = expander.report(site);
            Err(Error::no_cond_expand_clause(form, location))
        }
        Some(Some(body)) => Ok(sequence(body)),
    }
}

/// R7RS §4.1.7: "(include ⟨string1⟩ ⟨string2⟩ ...)".
pub(super) fn include(expander: &mut Expander<'_>, site: &Site) -> Result<Stx, Error> {
    include_files(expander, site, false)
}

/// R7RS §4.1.7: "include-ci reads each file as if it began with the
/// #!fold-case directive."
pub(super) fn include_ci(expander: &mut Expander<'_>, site: &Site) -> Result<Stx, Error> {
    include_files(expander, site, true)
}

/// R7RS §4.1.7: "Both include and include-ci take one or more filenames
/// expressed as string literals, apply an implementation-specific
/// algorithm to find corresponding files, read the contents of the files
/// in the specified order as if by repeated applications of read, and
/// effectively replace the include or include-ci expression with a begin
/// expression containing what was read from the files." The algorithm is
/// the embedder's include resolver, which is told the name of the source
/// the include is in.
fn include_files(expander: &mut Expander<'_>, site: &Site, fold_case: bool) -> Result<Stx, Error> {
    let heap = &*expander.heap;
    let filenames: Option<Vec<StringHandle>> = operands(heap, site)
        .spine(heap)
        .map(|element| match element.stx {
            Stx::Datum(Value::String(filename)) => Some(filename),
            _ => None,
        })
        .collect();
    let Some(filenames) = filenames.filter(|filenames| !filenames.is_empty()) else {
        return Err(expander.malformed(site));
    };
    let mut forms = Vec::new();
    for filename in filenames {
        expander.read_file(site, filename, fold_case, &mut forms)?;
    }
    Ok(sequence(list(forms)))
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
    /// The expressions of the first clause of `clauses` whose requirement
    /// holds, `Some(None)` when none does, and `None` when a clause or a
    /// requirement up to the true one is not well formed. A clause whose
    /// requirement is `else` holds.
    fn select_clause(&self, clauses: &Stx) -> Option<Option<Stx>> {
        let heap = &*self.heap;
        for clause in clauses.spine(heap) {
            let clause = clause.stx;
            clause.length_if_proper(heap)?;
            let requirement = clause.car(heap)?;
            if self.denotes(&requirement, Symbol::ELSE) || self.requirement(&requirement)? {
                return Some(Some(clause.cdr(heap)?));
            }
        }
        Some(None)
    }

    /// Whether the feature requirement `requirement` holds, `None` when it
    /// is not well formed. R7RS §4.2.1: "The value of a ⟨feature
    /// requirement⟩ is determined by replacing each ⟨feature identifier⟩
    /// and (library ⟨library name⟩) on the implementation's lists with #t,
    /// and all other feature identifiers and library names with #f, then
    /// evaluating the resulting expression as a Scheme boolean expression
    /// under the normal interpretation of and, or, and not." No library
    /// can be imported yet, so every `library` requirement is false.
    fn requirement(&self, requirement: &Stx) -> Option<bool> {
        let heap = &*self.heap;
        let mut steps = vec![Step::Evaluate(requirement.clone())];
        let mut values: Vec<bool> = Vec::new();
        // The requirements being evaluated, which a circular one meets
        // again.
        let mut open = OpenObjects::default();
        while let Some(step) = steps.pop() {
            match step {
                Step::Evaluate(requirement) => {
                    if let Some(identifier) = requirement.identifier() {
                        let name = self.symbols.name(identifier.plain());
                        values.push(FEATURES.contains(&name));
                        continue;
                    }
                    let head = requirement.car(heap)?;
                    let operands = requirement.cdr(heap)?;
                    let count = operands.length_if_proper(heap)?;
                    if self.denotes(&head, Symbol::LIBRARY) {
                        (count == 1).then_some(())?;
                        values.push(false);
                        continue;
                    }
                    let operator = self.denoted(&head, &OPERATORS)?;
                    if matches!(operator, Operator::Not) && count != 1 {
                        return None;
                    }
                    let object = requirement.object();
                    if !open.enter(object) {
                        return None;
                    }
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

    /// Reads every datum of the file `filename`, which the form at `site`
    /// includes, onto `forms`, and records the span of each pair it read
    /// under the name the resolver resolved the file to, which identifies
    /// it from then on. R7RS §4.1.7: the files are read "as if by repeated
    /// applications of read". A file the resolver does not supply or the
    /// reader cannot read is an error, and so is the file the include is in
    /// or one an include read that file from, directly or not, whose
    /// expansion would never end.
    fn read_file(
        &mut self,
        site: &Site,
        filename: StringHandle,
        fold_case: bool,
        forms: &mut Vec<Stx>,
    ) -> Result<(), Error> {
        let name = self.heap.string(filename).to_str().into_owned();
        let including = self.at(site.span.as_ref()).source;
        let found = match self.resolver {
            Some(resolver) => resolver(&name, &including),
            None => Err("no include resolver".to_owned()),
        };
        let found = found.and_then(|(resolved, text)| {
            if self.is_open(Rc::clone(&including), &resolved) {
                return Err("the file includes itself".to_owned());
            }
            Ok((resolved, text))
        });
        let (resolved, text) = found.map_err(|reason| {
            let reason = Value::String(self.heap.alloc_string(reason));
            Error::include_failed(Value::String(filename), reason, self.location(site))
        })?;
        let source: Rc<str> = Rc::from(resolved);
        self.spans
            .includers
            .insert(SourceRead(Rc::clone(&source)), including);
        let mut reader = Reader::new(&text);
        if fold_case {
            reader = reader.fold_case();
        }
        while let Some(datum) = reader
            .read(self.heap, self.symbols)
            .map_err(|error| Error::read(error, &source))?
        {
            self.spans
                .included
                .extend(reader.spans().entries().map(|(object, range)| {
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

    /// Whether the file `name` is `source` or a file an include read
    /// `source` from, directly or through other includes.
    fn is_open(&self, mut source: Rc<str>, name: &str) -> bool {
        loop {
            if *source == *name {
                return true;
            }
            match self.spans.includers.get(&SourceRead(source)) {
                Some(including) => source = Rc::clone(including),
                None => return false,
            }
        }
    }
}

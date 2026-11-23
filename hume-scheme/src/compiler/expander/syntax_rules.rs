//! `syntax-rules` macros: a transformer spec compiled into rules, and the
//! expansion of a use of a macro.
//!
//! Each rule is a pattern and a template. A use is matched against each
//! rule's pattern in turn, which binds each pattern variable to the part of
//! the use it matches. A variable under ellipses in the pattern is bound to
//! a sequence of parts, one level of nesting per ellipsis, and the template
//! repeats what an ellipsis follows once per part. The first rule that
//! matches is transcribed, and every identifier its template inserts is
//! renamed, once per transcription, to an identifier resolved where the
//! spec was.
//!
//! Compiling a spec, matching a use, transcribing a template and dropping
//! what they built keep their pending work on stacks, so a spec or a use of
//! any depth is handled in constant Rust stack.

use std::collections::hash_map::Entry;
use std::mem;
use std::ops::Range;

use rustc_hash::FxHashMap;

use super::derived::operands;
use super::stx::{Element, Identifier, OpenObjects, Stx};
use super::{Denotation, Expander, Sight, Site};
use crate::equivalence;
use crate::error::Error;
use crate::heap::{Heap, HeapRef, Rooted};
use crate::symbol::Symbol;
use crate::value::Value;

/// A macro a `syntax-rules` spec specifies.
pub(crate) struct Macro {
    rules: Vec<Rule>,
    /// Where its literals and the identifiers its templates insert are
    /// resolved: the scopes open where the spec was, then the environment of
    /// the form the spec is in. The macro lives in that environment, in the
    /// scopes of a compile in it, or among its hidden bindings, so the
    /// environment outlives it and the handle needs no root of its own.
    sight: Sight,
    /// The spec as data, which holds every constant of the rules, so they
    /// live as long as the macro.
    _spec: Rooted,
}

struct Rule {
    /// The pattern of what follows the keyword.
    pattern: Pattern,
    template: Template,
    /// How many ellipses each pattern variable is under, by index.
    depths: Vec<usize>,
    /// Each identifier the template inserts, by index.
    inserted: Vec<Identifier>,
}

enum Pattern {
    /// Matches any form, which the pattern variable of this index is bound
    /// to.
    Variable(usize),
    /// Matches any form.
    Underscore,
    /// Matches an identifier that has the same binding.
    Literal(Identifier),
    /// Matches an equal datum.
    Constant(Value),
    List(Box<Sequence>),
    Vector(Box<Sequence>),
}

/// The elements of a list or a vector pattern.
struct Sequence {
    before: Vec<Pattern>,
    repeated: Option<Repeated>,
    /// What the rest of a list after its elements matches, `None` when only
    /// the empty list does.
    tail: Option<Pattern>,
}

/// A subpattern an ellipsis follows, and the patterns after the ellipsis.
struct Repeated {
    pattern: Pattern,
    /// The pattern variables `pattern` binds.
    variables: Range<usize>,
    after: Vec<Pattern>,
}

enum Template {
    /// The form the pattern variable of this index is bound to.
    Variable(usize),
    /// The rule's inserted identifier of this index.
    Insert(usize),
    Constant(Value),
    List {
        parts: Vec<Part>,
        tail: Box<Template>,
    },
    Vector(Vec<Part>),
}

/// An element of a list or a vector template.
struct Part {
    template: Template,
    /// For each ellipsis after the template, outermost first, the pattern
    /// variables whose parts its repetitions take in turn.
    repeats: Vec<Vec<usize>>,
}

/// What a pattern variable is bound to: the form it matched, or, under an
/// ellipsis, what it is bound to in each repetition.
enum Match {
    One(Stx),
    Many(Vec<Match>),
}

impl Sequence {
    /// Moves the sequence's patterns to `into`, leaving it empty.
    fn take_patterns(&mut self, into: &mut Vec<Pattern>) {
        into.append(&mut self.before);
        if let Some(Repeated {
            pattern, mut after, ..
        }) = self.repeated.take()
        {
            into.push(pattern);
            into.append(&mut after);
        }
        into.extend(self.tail.take());
    }
}

impl Drop for Sequence {
    /// Drops the sequences nested in this one from a stack, so a pattern
    /// nested to any depth drops in constant Rust stack.
    fn drop(&mut self) {
        let mut pending = Vec::new();
        self.take_patterns(&mut pending);
        while let Some(mut pattern) = pending.pop() {
            if let Pattern::List(sequence) | Pattern::Vector(sequence) = &mut pattern {
                sequence.take_patterns(&mut pending);
            }
        }
    }
}

impl Template {
    /// Moves the list and vector templates the template is built of to
    /// `into`, leaving it with none.
    fn take_nested(&mut self, into: &mut Vec<Template>) {
        let parts = match self {
            Self::List { parts, tail } => {
                if matches!(**tail, Self::List { .. } | Self::Vector(_)) {
                    into.push(mem::replace(&mut **tail, Self::Constant(Value::EmptyList)));
                }
                parts
            }
            Self::Vector(parts) => parts,
            Self::Variable(_) | Self::Insert(_) | Self::Constant(_) => return,
        };
        into.extend(
            parts
                .iter_mut()
                .filter(|part| matches!(part.template, Self::List { .. } | Self::Vector(_)))
                .map(|part| mem::replace(&mut part.template, Self::Constant(Value::EmptyList))),
        );
    }
}

impl Drop for Template {
    /// Drops the templates nested in this one from a stack, so a template
    /// nested to any depth drops in constant Rust stack.
    fn drop(&mut self) {
        let mut pending = Vec::new();
        self.take_nested(&mut pending);
        while let Some(mut template) = pending.pop() {
            template.take_nested(&mut pending);
        }
    }
}

impl Drop for Match {
    /// Drops the bindings nested in this one from a stack, so a variable
    /// under any number of ellipses drops in constant Rust stack.
    fn drop(&mut self) {
        let Self::Many(parts) = self else {
            return;
        };
        let mut pending = mem::take(parts);
        while let Some(mut binding) = pending.pop() {
            if let Self::Many(parts) = &mut binding {
                pending.append(parts);
            }
        }
    }
}

/// Why a spec specifies no macro.
enum Fault {
    /// It is not a `syntax-rules` spec.
    Malformed,
    /// A pattern binds this variable twice.
    Duplicate(Identifier),
}

impl Macro {
    /// The macro the `syntax-rules` spec at `site` specifies. R7RS §4.3.2:
    /// "(syntax-rules (⟨literal⟩ ...) ⟨syntax rule⟩ ...)" and
    /// "(syntax-rules ⟨ellipsis⟩ (⟨literal⟩ ...) ⟨syntax rule⟩ ...)".
    pub(super) fn compile(expander: &mut Expander<'_>, site: &Site) -> Result<Self, Error> {
        let rules = Spec::read(expander, site)
            .and_then(|spec| spec.rules.iter().map(|rule| spec.rule(rule)).collect());
        let rules = match rules {
            Ok(rules) => rules,
            Err(Fault::Malformed) => return Err(expander.malformed(site)),
            Err(Fault::Duplicate(variable)) => {
                return Err(expander.duplicate_variable(&variable, site));
            }
        };
        let spec = site.form.to_datum(expander.heap);
        Ok(Self {
            rules,
            sight: expander.here(),
            _spec: expander.heap.root(spec),
        })
    }

    /// What the use of the macro at `site` expands to. R7RS §4.3.2: "A use
    /// of a macro whose keyword is associated with a transformer specified
    /// by syntax-rules is matched against the patterns contained in the
    /// ⟨syntax rule⟩s, beginning with the leftmost ⟨syntax rule⟩. When a
    /// match is found, the macro use is transcribed hygienically according
    /// to the template." "It is an error to use a macro keyword, within the
    /// scope of its binding, in an expression that does not match any of
    /// the patterns", and so is a use whose output cannot be built.
    pub(super) fn expand(&self, expander: &mut Expander<'_>, site: &Site) -> Result<Stx, Error> {
        let operands = operands(expander.heap, site);
        let matched = self.rules.iter().find_map(|rule| {
            let bindings = self.matches(expander, rule, operands.clone())?;
            Some((rule, bindings))
        });
        let expanded = matched.and_then(|(rule, bindings)| self.transcribe(rule, &bindings));
        expanded.ok_or_else(|| expander.malformed(site))
    }

    /// What the pattern variables of `rule` are bound to when `operands`,
    /// what follows a use's keyword, matches its pattern, `None` when it
    /// does not.
    fn matches(&self, expander: &Expander<'_>, rule: &Rule, operands: Stx) -> Option<Vec<Match>> {
        let heap = &*expander.heap;
        let mut bindings: Vec<Match> = rule
            .depths
            .iter()
            .map(|_| Match::Many(Vec::new()))
            .collect();
        let mut work = vec![Matching::Match {
            pattern: &rule.pattern,
            input: operands,
            level: 0,
        }];
        while let Some(next) = work.pop() {
            let (pattern, input, level) = match next {
                Matching::Match {
                    pattern,
                    input,
                    level,
                } => (pattern, input, level),
                Matching::Repetition { variables, level } => {
                    for variable in variables {
                        if rule.depths[variable] > level {
                            innermost(&mut bindings[variable], level - 1)
                                .push(Match::Many(Vec::new()));
                        }
                    }
                    continue;
                }
            };
            match pattern {
                &Pattern::Variable(variable) => match rule.depths[variable] {
                    0 => bindings[variable] = Match::One(input),
                    depth => innermost(&mut bindings[variable], depth - 1).push(Match::One(input)),
                },
                Pattern::Underscore => {}
                // "An element in the input matches a literal identifier if
                // and only if it is an identifier and either both its
                // occurrence in the macro expression and its occurrence in
                // the macro definition have the same lexical binding, or the
                // two identifiers are the same and both have no lexical
                // binding."
                Pattern::Literal(literal) => {
                    let identifier = input.identifier()?;
                    let here = expander.denote_here(identifier);
                    if here != expander.denote(literal, self.sight) {
                        return None;
                    }
                }
                // "P is a constant and E is equal to P in the sense of the
                // equal? procedure."
                &Pattern::Constant(constant) => {
                    if !equal(heap, constant, &input) {
                        return None;
                    }
                }
                // Without an ellipsis, only the elements the pattern names
                // are read, and the tail pattern matches the rest of the
                // list as it is.
                Pattern::List(sequence) if sequence.repeated.is_none() => {
                    let mut rest = input;
                    for pattern in &sequence.before {
                        let element = rest.car(heap)?;
                        rest = rest.cdr(heap)?;
                        work.push(Matching::Match {
                            pattern,
                            input: element,
                            level,
                        });
                    }
                    match &sequence.tail {
                        Some(pattern) => work.push(Matching::Match {
                            pattern,
                            input: rest,
                            level,
                        }),
                        None if rest.is_empty_list() => {}
                        None => return None,
                    }
                }
                // A circular list has no final cdr.
                Pattern::List(sequence) => {
                    let mut spine = input.spine(heap);
                    let elements = spine.by_ref().collect();
                    let rest = spine.acyclic_rest()?;
                    queue_sequence(sequence, elements, rest, level, &mut work)?;
                }
                Pattern::Vector(sequence) => {
                    let elements = input
                        .elements(heap)?
                        .into_iter()
                        .map(|stx| Element { stx, holder: None })
                        .collect();
                    let rest = Stx::of(Value::EmptyList);
                    queue_sequence(sequence, elements, rest, level, &mut work)?;
                }
            }
        }
        Some(bindings)
    }

    /// The template of `rule` with the pattern variables bound as `bindings`
    /// has them, `None` when the output cannot be built: when the variables
    /// an ellipsis repeats over are bound to sequences of different
    /// lengths. R7RS §4.3.2: "It is an error if the output cannot be built
    /// up as specified." Each identifier the template inserts is renamed
    /// once per transcription. §4.3: "If a macro transformer inserts a
    /// binding for an identifier (variable or keyword), the identifier will
    /// in effect be renamed throughout its scope to avoid conflicts with
    /// other identifiers", and "If a macro transformer inserts a free
    /// reference to an identifier, the reference refers to the binding that
    /// was visible where the transformer was specified, regardless of any
    /// local bindings that surround the use of the macro."
    fn transcribe(&self, rule: &Rule, bindings: &[Match]) -> Option<Stx> {
        let inserted: Vec<Stx> = rule
            .inserted
            .iter()
            .map(|name| Stx::Identifier(Identifier::lexical(name.clone(), self.sight)))
            .collect();
        // What each pattern variable is bound to in the repetitions being
        // transcribed.
        let mut current: Vec<&Match> = bindings.iter().collect();
        let mut work = vec![Building::Transcribe(&rule.template)];
        let mut results: Vec<Stx> = Vec::new();
        while let Some(next) = work.pop() {
            match next {
                Building::Transcribe(template) => match template {
                    &Template::Variable(variable) => {
                        let Match::One(stx) = current[variable] else {
                            return None;
                        };
                        results.push(stx.clone());
                    }
                    &Template::Insert(index) => results.push(inserted[index].clone()),
                    &Template::Constant(value) => results.push(Stx::of(value)),
                    Template::List { parts, tail } => {
                        work.push(Building::List {
                            start: results.len(),
                        });
                        work.push(Building::Transcribe(tail));
                        queue_parts(parts, &current, &mut work)?;
                    }
                    Template::Vector(parts) => {
                        work.push(Building::Vector {
                            start: results.len(),
                        });
                        queue_parts(parts, &current, &mut work)?;
                    }
                },
                Building::Repeat(mut repeat) => {
                    if repeat.next == repeat.count {
                        for &(variable, binding) in &repeat.drivers {
                            current[variable] = binding;
                        }
                        continue;
                    }
                    for &(variable, binding) in &repeat.drivers {
                        let Match::Many(parts) = binding else {
                            unreachable!("an ellipsis repeats over sequences");
                        };
                        current[variable] = &parts[repeat.next];
                    }
                    let (part, inner) = (repeat.part, repeat.level + 1);
                    repeat.next += 1;
                    work.push(Building::Repeat(repeat));
                    work.push(match part.repeats.get(inner) {
                        Some(_) => Building::Repeat(Repeat::start(part, inner, &current)?),
                        None => Building::Transcribe(&part.template),
                    });
                }
                Building::List { start } => {
                    let mut items = results.split_off(start);
                    let tail = items.pop().expect("a list's tail is transcribed last");
                    results.push(if items.is_empty() {
                        tail
                    } else {
                        Stx::list(items, tail)
                    });
                }
                Building::Vector { start } => {
                    let items = results.split_off(start);
                    results.push(Stx::vector(items));
                }
            }
        }
        let [stx] = <[Stx; 1]>::try_from(results)
            .ok()
            .expect("a transcription leaves its template's form");
        Some(stx)
    }
}

/// What is left to match a use against a pattern.
enum Matching<'p> {
    /// Match `input` against `pattern`, under `level` ellipses.
    Match {
        pattern: &'p Pattern,
        input: Stx,
        level: usize,
    },
    /// Open the next repetition, under `level` ellipses, of `variables`.
    Repetition {
        variables: Range<usize>,
        level: usize,
    },
}

/// The sequence `levels` repetitions down `binding`, each the last one
/// opened, which a pattern variable's next part joins.
fn innermost(mut binding: &mut Match, levels: usize) -> &mut Vec<Match> {
    for _ in 0..levels {
        let Match::Many(parts) = binding else {
            unreachable!("a variable under ellipses is bound to sequences");
        };
        binding = parts
            .last_mut()
            .expect("each level has its repetition opened");
    }
    let Match::Many(parts) = binding else {
        unreachable!("a variable under ellipses is bound to sequences");
    };
    parts
}

/// Queues the matching of `elements`, those of a list or a vector, and of
/// `rest`, what follows them in a list, against `sequence`, which has an
/// ellipsis or is a vector's, under `level` ellipses. `None` when their
/// number or `rest` rules a match out. R7RS §4.3.2: "P is of the form
/// (P1 ... Pk Pe ⟨ellipsis⟩ Pm+1 ... Pn . Px) where E is a list or
/// improper list of n elements, the first k of which
/// match P1 through Pk, respectively, whose next m−k elements each match
/// Pe, whose remaining n−m elements match Pm+1 through Pn, and whose nth and
/// final cdr matches Px", and without an ellipsis "E is a list or improper
/// list of n or more elements that match P1 through Pn, respectively, and
/// whose nth tail matches Pn+1".
fn queue_sequence<'p>(
    sequence: &'p Sequence,
    elements: Vec<Element>,
    rest: Stx,
    level: usize,
    work: &mut Vec<Matching<'p>>,
) -> Option<()> {
    let before = sequence.before.len();
    let repeated_end = match &sequence.repeated {
        Some(repeated) => elements.len().checked_sub(repeated.after.len())?,
        None => before,
    };
    if repeated_end < before || elements.len() < before {
        return None;
    }
    let tail = match (&sequence.repeated, &sequence.tail) {
        (None, Some(_)) => {
            unreachable!("a list pattern with no ellipsis is matched element by element")
        }
        (None, None) if elements.len() > before => return None,
        (_, None) if !rest.is_empty_list() => return None,
        (_, None) => None,
        (Some(_), Some(tail)) => Some((tail, rest)),
    };
    if let Some((pattern, input)) = tail {
        work.push(Matching::Match {
            pattern,
            input,
            level,
        });
    }
    let mut inputs = elements.into_iter().map(|element| element.stx);
    let leading: Vec<Stx> = inputs.by_ref().take(before).collect();
    if let Some(repeated) = &sequence.repeated {
        let repeats: Vec<Stx> = inputs.by_ref().take(repeated_end - before).collect();
        for (pattern, input) in repeated.after.iter().zip(inputs) {
            work.push(Matching::Match {
                pattern,
                input,
                level,
            });
        }
        // Each repetition opens before its element is matched.
        for input in repeats.into_iter().rev() {
            work.push(Matching::Match {
                pattern: &repeated.pattern,
                input,
                level: level + 1,
            });
            work.push(Matching::Repetition {
                variables: repeated.variables.clone(),
                level: level + 1,
            });
        }
    }
    for (pattern, input) in sequence.before.iter().zip(leading) {
        work.push(Matching::Match {
            pattern,
            input,
            level,
        });
    }
    Some(())
}

/// Whether `input` is `constant`, a pattern's string, character, boolean,
/// number or `()`, in the sense of `equal?`.
fn equal(heap: &Heap, constant: Value, input: &Stx) -> bool {
    let &Stx::Datum(input) = input else {
        return false;
    };
    equivalence::equal(heap, constant, input)
}

/// What is left to transcribe a template.
enum Building<'t, 'm> {
    Transcribe(&'t Template),
    /// The repetitions of an ellipsis.
    Repeat(Repeat<'t, 'm>),
    /// Build a list of the forms from the `start`th on, the last its tail.
    List {
        start: usize,
    },
    /// Build a vector of the forms from the `start`th on.
    Vector {
        start: usize,
    },
}

/// The repetitions of the ellipsis after the template of `part` at index
/// `level` of its ellipses.
struct Repeat<'t, 'm> {
    part: &'t Part,
    level: usize,
    /// Each pattern variable the ellipsis repeats over, with what it is
    /// bound to outside the repetitions.
    drivers: Vec<(usize, &'m Match)>,
    count: usize,
    /// The repetition transcribed next.
    next: usize,
}

impl<'t, 'm> Repeat<'t, 'm> {
    /// The repetitions of the ellipsis at index `level` of those after
    /// `part`, with the pattern variables bound as `current` has them,
    /// `None` when the variables it repeats over are bound to sequences of
    /// different lengths, or under fewer ellipses than repeat them.
    fn start(part: &'t Part, level: usize, current: &[&'m Match]) -> Option<Self> {
        let drivers: Vec<(usize, &Match)> = part.repeats[level]
            .iter()
            .map(|&variable| (variable, current[variable]))
            .collect();
        let mut lengths = drivers.iter().map(|&(_, binding)| match binding {
            Match::Many(parts) => Some(parts.len()),
            Match::One(_) => None,
        });
        let count = lengths.next().flatten()?;
        lengths.all(|length| length == Some(count)).then_some(Self {
            part,
            level,
            drivers,
            count,
            next: 0,
        })
    }
}

/// Queues the transcription of `parts`, the elements of a list or a vector
/// template, with the pattern variables bound as `current` has them. `None`
/// when an ellipsis among them cannot be repeated.
fn queue_parts<'t, 'm>(
    parts: &'t [Part],
    current: &[&'m Match],
    work: &mut Vec<Building<'t, 'm>>,
) -> Option<()> {
    for part in parts.iter().rev() {
        work.push(if part.repeats.is_empty() {
            Building::Transcribe(&part.template)
        } else {
            Building::Repeat(Repeat::start(part, 0, current)?)
        });
    }
    Some(())
}

/// A spec being compiled.
struct Spec<'e, 'a> {
    expander: &'e Expander<'a>,
    /// What the ellipsis denotes where the spec is.
    ellipsis: Denotation,
    literals: Vec<Identifier>,
    rules: Vec<Stx>,
}

/// The pattern variables of a rule.
#[derive(Default)]
struct Variables {
    indices: FxHashMap<Identifier, usize>,
    /// How many ellipses each is under, by index.
    depths: Vec<usize>,
}

impl<'e, 'a> Spec<'e, 'a> {
    /// The parts of the spec at `site`. R7RS §4.3.2: "It is an error if
    /// any of the ⟨literal⟩s, or the ⟨ellipsis⟩ in the second form, is not
    /// an identifier."
    fn read(expander: &'e Expander<'a>, site: &Site) -> Result<Self, Fault> {
        let heap = &*expander.heap;
        let mut operands = site.form.spine(heap).skip(1).map(|element| element.stx);
        let first = operands.next().ok_or(Fault::Malformed)?;
        let (ellipsis, literals) = match first.identifier() {
            Some(ellipsis) => (ellipsis.clone(), operands.next().ok_or(Fault::Malformed)?),
            None => (Identifier::primitive(Symbol::ELLIPSIS), first),
        };
        let literals = literals
            .proper_list_of(heap, |literal| literal.identifier().cloned())
            .ok_or(Fault::Malformed)?;
        Ok(Self {
            expander,
            ellipsis: expander.denote_here(&ellipsis),
            literals,
            rules: operands.collect(),
        })
    }

    /// The rule `rule` is. R7RS §4.3.2: "It is also an error if ⟨syntax
    /// rule⟩ is not of the form (⟨pattern⟩ ⟨template⟩)", and "The
    /// ⟨pattern⟩ in a ⟨syntax rule⟩ is a list ⟨pattern⟩ whose first element
    /// is an identifier." "The keyword at the beginning of the pattern in a
    /// ⟨syntax rule⟩ is not involved in the matching and is considered
    /// neither a pattern variable nor a literal identifier."
    fn rule(&self, rule: &Stx) -> Result<Rule, Fault> {
        let heap = &*self.expander.heap;
        if rule.length_if_proper(heap) != Some(2) {
            return Err(Fault::Malformed);
        }
        let mut parts = rule.spine(heap).map(|element| element.stx);
        let (Some(pattern), Some(template)) = (parts.next(), parts.next()) else {
            unreachable!("a rule has two elements");
        };
        let keyword = pattern.car(heap);
        if keyword.as_ref().and_then(Stx::identifier).is_none() {
            return Err(Fault::Malformed);
        }
        let operands = pattern
            .cdr(heap)
            .expect("a pattern with a keyword is a list");
        let mut variables = Variables::default();
        let pattern = self.pattern(operands, &mut variables)?;
        let (template, inserted) = self.template(template, &variables)?;
        Ok(Rule {
            pattern,
            template,
            depths: variables.depths,
            inserted,
        })
    }

    /// Whether `identifier` is the ellipsis where the spec is. R7RS §4.3.2:
    /// "A subpattern followed by ⟨ellipsis⟩ can match zero or more elements
    /// of the input, unless ⟨ellipsis⟩ appears in the ⟨literal⟩s, in which
    /// case it is matched as a literal."
    fn is_ellipsis(&self, stx: &Stx) -> bool {
        stx.identifier()
            .is_some_and(|identifier| !self.literals.contains(identifier))
            && self.expander.denotes_as(stx, &self.ellipsis)
    }

    /// The pattern `pattern` is, binding its pattern variables in
    /// `variables`. R7RS §7.1.5: a ⟨pattern⟩ is an identifier, `_`, a list
    /// or a vector of ⟨pattern⟩s with at most one ⟨ellipsis⟩, after a
    /// ⟨pattern⟩, and a list may end in ". ⟨pattern⟩", or a ⟨pattern datum⟩:
    /// a string, character, boolean or number.
    fn pattern(&self, pattern: Stx, variables: &mut Variables) -> Result<Pattern, Fault> {
        enum Step {
            Visit {
                stx: Stx,
                depth: usize,
            },
            /// Build a sequence from the last patterns built, which the
            /// variables from the `start`th on are bound in.
            Build {
                shape: Shape,
                start: usize,
                entered: Option<HeapRef>,
            },
        }
        let heap = &*self.expander.heap;
        // The pairs and vectors of the sequences being compiled.
        let mut open = OpenObjects::default();
        let mut steps = vec![Step::Visit {
            stx: pattern,
            depth: 0,
        }];
        let mut results: Vec<(Pattern, Range<usize>)> = Vec::new();
        while let Some(step) = steps.pop() {
            match step {
                Step::Visit { stx, depth } => {
                    let start = variables.depths.len();
                    let pattern = match &stx {
                        Stx::Identifier(identifier) => {
                            self.pattern_identifier(&stx, identifier, depth, variables)?
                        }
                        Stx::Datum(Value::Pair(_) | Value::Vector(_))
                        | Stx::List(_)
                        | Stx::Vector(_) => {
                            let entered = enter(&mut open, &stx)?;
                            let (elements, rest) = sequence(heap, &stx)?;
                            let shape = self.shape(&elements, rest.as_ref())?;
                            steps.push(Step::Build {
                                shape,
                                start,
                                entered,
                            });
                            if let Some(rest) = rest.filter(|rest| !rest.is_empty_list()) {
                                steps.push(Step::Visit { stx: rest, depth });
                            }
                            let ellipsis = shape.repeated.map(|repeated| repeated + 1);
                            for (index, element) in elements.into_iter().enumerate().rev() {
                                let depth = match index {
                                    index if Some(index) == ellipsis => continue,
                                    index if Some(index) == shape.repeated => depth + 1,
                                    _ => depth,
                                };
                                steps.push(Step::Visit {
                                    stx: element,
                                    depth,
                                });
                            }
                            continue;
                        }
                        &Stx::Datum(
                            constant @ (Value::String(_)
                            | Value::Char(_)
                            | Value::Bool(_)
                            | Value::Fixnum(_)
                            | Value::Flonum(_)
                            | Value::EmptyList),
                        ) => Pattern::Constant(constant),
                        Stx::Datum(_) => return Err(Fault::Malformed),
                    };
                    results.push((pattern, start..variables.depths.len()));
                }
                Step::Build {
                    shape,
                    start,
                    entered,
                } => {
                    open.leave(entered);
                    let count = shape.elements() + usize::from(shape.tail);
                    let mut children = results.split_off(results.len() - count).into_iter();
                    let before = shape.repeated.unwrap_or(shape.length);
                    let leading = children
                        .by_ref()
                        .take(before)
                        .map(|(pattern, _)| pattern)
                        .collect();
                    let repeated = shape.repeated.map(|repeated| {
                        let (pattern, variables) =
                            children.next().expect("the repeated pattern was built");
                        let after = shape.length - repeated - 2;
                        Repeated {
                            pattern,
                            variables,
                            after: children
                                .by_ref()
                                .take(after)
                                .map(|(pattern, _)| pattern)
                                .collect(),
                        }
                    });
                    let tail = children.next().map(|(pattern, _)| pattern);
                    let sequence = Box::new(Sequence {
                        before: leading,
                        repeated,
                        tail,
                    });
                    let pattern = if shape.vector {
                        Pattern::Vector(sequence)
                    } else {
                        Pattern::List(sequence)
                    };
                    results.push((pattern, start..variables.depths.len()));
                }
            }
        }
        let [(pattern, _)] = <[_; 1]>::try_from(results)
            .ok()
            .expect("compiling a pattern leaves its pattern");
        Ok(pattern)
    }

    /// The pattern the identifier `stx` is, under `depth` ellipses. R7RS
    /// §4.3.2: "If an underscore appears in the ⟨literal⟩s list, then that
    /// takes precedence and underscores in the ⟨pattern⟩ match as
    /// literals." "All other identifiers appearing within a ⟨pattern⟩ are
    /// pattern variables", and "It is an error for the same pattern variable
    /// to appear more than once in a ⟨pattern⟩."
    fn pattern_identifier(
        &self,
        stx: &Stx,
        identifier: &Identifier,
        depth: usize,
        variables: &mut Variables,
    ) -> Result<Pattern, Fault> {
        if self.literals.contains(identifier) {
            return Ok(Pattern::Literal(identifier.clone()));
        }
        if self.expander.denotes(stx, Symbol::UNDERSCORE) {
            return Ok(Pattern::Underscore);
        }
        // An ellipsis here follows no subpattern.
        if self.is_ellipsis(stx) {
            return Err(Fault::Malformed);
        }
        match variables.indices.entry(identifier.clone()) {
            Entry::Occupied(_) => Err(Fault::Duplicate(identifier.clone())),
            Entry::Vacant(entry) => {
                let index = variables.depths.len();
                entry.insert(index);
                variables.depths.push(depth);
                Ok(Pattern::Variable(index))
            }
        }
    }

    /// The shape of a list or vector pattern of `elements`, followed by
    /// `rest` for a list: at most one ellipsis, which follows an element.
    fn shape(&self, elements: &[Stx], rest: Option<&Stx>) -> Result<Shape, Fault> {
        let mut ellipses = (0..)
            .zip(elements)
            .filter(|(_, element)| self.is_ellipsis(element))
            .map(|(index, _)| index);
        let repeated = match (ellipses.next(), ellipses.next()) {
            (None, _) => None,
            (Some(ellipsis), None) if ellipsis > 0 => Some(ellipsis - 1),
            (Some(_), _) => return Err(Fault::Malformed),
        };
        Ok(Shape {
            vector: rest.is_none(),
            length: elements.len(),
            repeated,
            tail: rest.is_some_and(|rest| !rest.is_empty_list()),
        })
    }

    /// The template `template` is, with `variables` the pattern variables
    /// of its rule, and the identifiers it inserts. R7RS §4.3.2: "Pattern
    /// variables that occur in subpatterns followed by one or more instances
    /// of the identifier ⟨ellipsis⟩ are allowed only in subtemplates that are
    /// followed by as many instances of ⟨ellipsis⟩." "Identifiers that
    /// appear in the template but are not pattern variables or the
    /// identifier ⟨ellipsis⟩ are inserted into the output as literal
    /// identifiers." "A template of the form (⟨ellipsis⟩ ⟨template⟩) is
    /// identical to ⟨template⟩, except that ellipses within the template have
    /// no special meaning."
    fn template(
        &self,
        template: Stx,
        variables: &Variables,
    ) -> Result<(Template, Vec<Identifier>), Fault> {
        enum Step {
            /// Compile `stx` under `depth` ellipses, where an ellipsis is an
            /// ordinary identifier when `escaped` holds.
            Visit {
                stx: Stx,
                depth: usize,
                escaped: bool,
            },
            /// Build a list or a vector template, under `depth` ellipses,
            /// from the last templates built: one per element, followed by
            /// as many ellipses as `ellipses` has for it, then a list's tail.
            Build {
                vector: bool,
                ellipses: Vec<usize>,
                depth: usize,
                entered: Option<HeapRef>,
            },
            /// The escaped template is built.
            Leave(Option<HeapRef>),
        }
        let heap = &*self.expander.heap;
        let mut inserted: Vec<Identifier> = Vec::new();
        let mut indices: FxHashMap<Identifier, usize> = FxHashMap::default();
        let mut open = OpenObjects::default();
        let mut steps = vec![Step::Visit {
            stx: template,
            depth: 0,
            escaped: false,
        }];
        // Each template built, with the pattern variables in it and how
        // many of the ellipses around each occurrence repeat it whole.
        let mut results: Vec<(Template, Vec<(usize, usize)>)> = Vec::new();
        while let Some(step) = steps.pop() {
            match step {
                Step::Visit {
                    stx,
                    depth,
                    escaped,
                } => match &stx {
                    Stx::Identifier(identifier) => {
                        if let Some(&variable) = variables.indices.get(identifier) {
                            let whole = depth
                                .checked_sub(variables.depths[variable])
                                .ok_or(Fault::Malformed)?;
                            results.push((Template::Variable(variable), vec![(variable, whole)]));
                        } else if !escaped && self.is_ellipsis(&stx) {
                            return Err(Fault::Malformed);
                        } else {
                            let index = *indices.entry(identifier.clone()).or_insert_with(|| {
                                inserted.push(identifier.clone());
                                inserted.len() - 1
                            });
                            results.push((Template::Insert(index), Vec::new()));
                        }
                    }
                    Stx::Datum(Value::Pair(_) | Value::Vector(_))
                    | Stx::List(_)
                    | Stx::Vector(_) => {
                        let entered = enter(&mut open, &stx)?;
                        let (elements, rest) = sequence(heap, &stx)?;
                        if !escaped
                            && elements
                                .first()
                                .is_some_and(|first| self.is_ellipsis(first))
                        {
                            let [_, inner] = &elements[..] else {
                                return Err(Fault::Malformed);
                            };
                            if !rest.as_ref().is_some_and(Stx::is_empty_list) {
                                return Err(Fault::Malformed);
                            }
                            steps.push(Step::Leave(entered));
                            steps.push(Step::Visit {
                                stx: inner.clone(),
                                depth,
                                escaped: true,
                            });
                            continue;
                        }
                        // Each element with the number of ellipses after it.
                        let mut parts: Vec<(Stx, usize)> = Vec::new();
                        for element in elements {
                            match parts.last_mut() {
                                Some((_, ellipses)) if !escaped && self.is_ellipsis(&element) => {
                                    *ellipses += 1;
                                }
                                _ => parts.push((element, 0)),
                            }
                        }
                        steps.push(Step::Build {
                            vector: rest.is_none(),
                            ellipses: parts.iter().map(|&(_, ellipses)| ellipses).collect(),
                            depth,
                            entered,
                        });
                        if let Some(rest) = rest {
                            steps.push(Step::Visit {
                                stx: rest,
                                depth,
                                escaped,
                            });
                        }
                        for (part, ellipses) in parts.into_iter().rev() {
                            steps.push(Step::Visit {
                                stx: part,
                                depth: depth + ellipses,
                                escaped,
                            });
                        }
                    }
                    &Stx::Datum(constant) => {
                        results.push((Template::Constant(constant), Vec::new()))
                    }
                },
                Step::Build {
                    vector,
                    ellipses,
                    depth,
                    entered,
                } => {
                    open.leave(entered);
                    let count = ellipses.len() + usize::from(!vector);
                    let mut children = results.split_off(results.len() - count).into_iter();
                    let mut occurrences = Vec::new();
                    let mut parts = Vec::with_capacity(ellipses.len());
                    for (ellipses, (template, mut found)) in
                        ellipses.into_iter().zip(children.by_ref())
                    {
                        let repeats = (depth + 1..=depth + ellipses)
                            .map(|level| repeated_over(&found, level))
                            .collect::<Result<_, _>>()?;
                        parts.push(Part { template, repeats });
                        occurrences.append(&mut found);
                    }
                    let template = match children.next() {
                        Some((tail, mut found)) => {
                            occurrences.append(&mut found);
                            Template::List {
                                parts,
                                tail: Box::new(tail),
                            }
                        }
                        None => Template::Vector(parts),
                    };
                    results.push((template, occurrences));
                }
                Step::Leave(entered) => {
                    open.leave(entered);
                }
            }
        }
        let [(template, _)] = <[_; 1]>::try_from(results)
            .ok()
            .expect("compiling a template leaves its template");
        Ok((template, inserted))
    }
}

/// The shape of a list or vector pattern.
#[derive(Clone, Copy)]
struct Shape {
    vector: bool,
    /// The number of its elements, an ellipsis included.
    length: usize,
    /// The index of the element an ellipsis follows.
    repeated: Option<usize>,
    /// Whether a list ends in a pattern other than `()`.
    tail: bool,
}

impl Shape {
    /// The number of its elements that are patterns.
    fn elements(self) -> usize {
        self.length - usize::from(self.repeated.is_some())
    }
}

/// The pattern variables the ellipsis at `level`, counted from the
/// outermost around a template, repeats over, of those `found` in the
/// template with how many ellipses around each occurrence repeat it whole:
/// the variables matched under the ellipses nearest to the occurrence. An
/// ellipsis no variable is repeated by has no number of repetitions, so
/// its output "cannot be built up as specified" (R7RS §4.3.2).
fn repeated_over(found: &[(usize, usize)], level: usize) -> Result<Vec<usize>, Fault> {
    let mut variables: Vec<usize> = found
        .iter()
        .filter(|&&(_, whole)| whole < level)
        .map(|&(variable, _)| variable)
        .collect();
    variables.sort_unstable();
    variables.dedup();
    if variables.is_empty() {
        return Err(Fault::Malformed);
    }
    Ok(variables)
}

/// Opens the pair or vector `stx` is, if the reader read it, in `open`, the
/// pairs and vectors of the sequences being compiled, and returns it. A
/// spec in which it is already open is circular, and malformed.
fn enter(open: &mut OpenObjects, stx: &Stx) -> Result<Option<HeapRef>, Fault> {
    let object = stx.object();
    if !open.enter(object) {
        return Err(Fault::Malformed);
    }
    Ok(object)
}

/// The elements of the list or vector `stx`, and, for a list, what ends its
/// spine. A circular list is malformed.
fn sequence(heap: &Heap, stx: &Stx) -> Result<(Vec<Stx>, Option<Stx>), Fault> {
    if let Some(elements) = stx.elements(heap) {
        return Ok((elements, None));
    }
    let mut spine = stx.spine(heap);
    let elements = spine.by_ref().map(|element| element.stx).collect();
    let rest = spine.acyclic_rest().ok_or(Fault::Malformed)?;
    Ok((elements, Some(rest)))
}

#[cfg(test)]
mod tests;

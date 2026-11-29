//! Import declarations and import sets. R7RS §5.2: "An import declaration
//! provides a way to import identifiers exported by a library. Each
//! ⟨import set⟩ names a set of bindings from a library and possibly
//! specifies local names for the imported bindings."
//!
//! An import set is answered against its library's exports without
//! building the set of each modifier: a name is looked up by translating it
//! inward through the modifiers, and the names a set yields are its
//! library's exports, or the identifiers of its outermost `only`,
//! translated outward. So each name a set yields or lists costs one
//! translation step per modifier, and an `only` reads no export it does not
//! list.
//!
//! A name has one meaning in a set, which both directions agree on. The
//! one way a set holds a name twice is a `rename` onto a name the set it
//! modifies keeps, as `+` in `(rename (scheme base) (- +))`: the name
//! means the rename's binding, and the binding it displaces leaves the
//! enumeration there. The set still yields the displaced binding, before
//! the enumeration, so the importing environment's rule for a name bound
//! twice decides, and its last binding is the one the name means.

use rustc_hash::{FxHashMap, FxHashSet};

use super::{Library, LibraryName};
use crate::compiler::{Export, Origin};
use crate::error::{Error, Location};
use crate::heap::{Heap, HeapRef};
use crate::lists::elements;
use crate::symbol::{Symbol, SymbolTable};
use crate::toplevel::TopLevel;
use crate::value::Value;

/// The import sets of `datum`, a top-level datum of `origin`, when it is an
/// import declaration, each with where it is: at its own span, or at the
/// declaration's when the reader gave the set none. `None` when it is no
/// import declaration. R7RS §7.1.7: "⟨import declaration⟩ −→ (import
/// ⟨import set⟩+)". A pair headed by `import` whose sets are no proper
/// list of one or more is `malformed import`.
pub(crate) fn import_declaration(
    heap: &Heap,
    datum: Value,
    origin: Origin,
    top: &TopLevel,
) -> Result<Option<Vec<(Value, Location)>>, Error> {
    let Value::Pair(pair) = datum else {
        return Ok(None);
    };
    let Value::Symbol(Symbol::IMPORT) = heap.car(pair) else {
        return Ok(None);
    };
    match elements(heap, heap.cdr(pair)) {
        Ok(sets) if !sets.is_empty() => Ok(Some(
            sets.into_iter()
                .map(|set| (set, origin.location(top, set, datum)))
                .collect(),
        )),
        _ => Err(Error::malformed_import(datum)),
    }
}

/// An import set: the library it names, and the modifiers around that
/// name, innermost first.
pub(crate) struct ImportSet {
    pub(crate) library: LibraryName,
    modifiers: Vec<Modified>,
}

/// One modifier of an import set, with the import set it modifies.
struct Modified {
    modifier: Modifier,
    /// The import set the modifier is around, which an identifier it lists
    /// must be a name of.
    inner: Value,
}

/// The kind of pair of a set's yield a name is translated outward for.
#[derive(Clone, Copy)]
enum Pair {
    /// A name of the enumeration, which a `rename` displaces when the name
    /// is one of its ⟨identifier2⟩s and none of its ⟨identifier1⟩s.
    Enumerated,
    /// The name of a displaced binding, which no modifier displaces again.
    Displaced,
}

/// The heads of the four modifiers.
const MODIFIERS: [Symbol; 4] = [Symbol::ONLY, Symbol::EXCEPT, Symbol::PREFIX, Symbol::RENAME];

enum Modifier {
    Only(FxHashSet<Symbol>),
    Except(FxHashSet<Symbol>),
    Prefix(Box<str>),
    /// Each ⟨identifier1⟩ with its ⟨identifier2⟩, and each ⟨identifier2⟩
    /// with its ⟨identifier1⟩.
    Rename {
        outward: FxHashMap<Symbol, Symbol>,
        inward: FxHashMap<Symbol, Symbol>,
    },
}

impl ImportSet {
    /// The import set `datum` stands for. R7RS §5.2: an import set takes
    /// the forms "⟨library name⟩", "(only ⟨import set⟩ ⟨identifier⟩ ...)",
    /// "(except ⟨import set⟩ ⟨identifier⟩ ...)", "(prefix ⟨import set⟩
    /// ⟨identifier⟩)" and "(rename ⟨import set⟩ (⟨identifier1⟩
    /// ⟨identifier2⟩) ...)". A list headed by `only`, `except`, `prefix`
    /// or `rename` is that modifier. A set that is not well formed, or
    /// that holds itself, is `malformed import`. The walk inward keeps no
    /// Rust stack per level.
    pub(crate) fn parse(heap: &Heap, symbols: &SymbolTable, datum: Value) -> Result<Self, Error> {
        let malformed = || Error::malformed_import(datum);
        let mut modifiers = Vec::new();
        let mut entered = FxHashSet::default();
        let mut set = datum;
        loop {
            let parts = match set {
                Value::Pair(pair) if entered.insert(HeapRef::from(pair)) => {
                    elements(heap, set).map_err(|_| malformed())?
                }
                _ => return Err(malformed()),
            };
            let (head, inner, listed) = match parts.as_slice() {
                [Value::Symbol(head), rest @ ..] if MODIFIERS.contains(head) => match rest {
                    [inner, listed @ ..] => (*head, *inner, listed),
                    [] => return Err(malformed()),
                },
                _ => break,
            };
            let modifier = match head {
                Symbol::ONLY => Modifier::Only(identifiers(listed).ok_or_else(malformed)?),
                Symbol::EXCEPT => Modifier::Except(identifiers(listed).ok_or_else(malformed)?),
                Symbol::PREFIX => match *listed {
                    [Value::Symbol(prefix)] => Modifier::Prefix(symbols.name(prefix).into()),
                    _ => return Err(malformed()),
                },
                _ => renames(heap, listed).ok_or_else(malformed)?,
            };
            modifiers.push(Modified { modifier, inner });
            set = inner;
        }
        let library = LibraryName::parse(heap, symbols, set).ok_or_else(malformed)?;
        modifiers.reverse();
        Ok(Self { library, modifiers })
    }

    /// Each name the set yields from `library`, the library it names, with
    /// what it binds the name to. An identifier an `only`, `except` or
    /// `rename` lists that is not a name of the set it modifies is
    /// `identifier not in import set`. R7RS §5.2: `only` and `except` take
    /// "the listed identifiers (after any renaming)", and "It is an error if
    /// any of the listed identifiers are not found in the original set";
    /// `rename` replaces "each instance of ⟨identifier1⟩ with
    /// ⟨identifier2⟩"; `prefix` "automatically renames all identifiers in
    /// the given ⟨import set⟩, prefixing each with the specified
    /// ⟨identifier⟩." The pairs come in order: each binding a `rename`
    /// displaces, inner modifiers first, then the enumeration, so of the
    /// pairs of one name the last is the binding the name means.
    pub(crate) fn yielded(
        &self,
        library: &Library,
        symbols: &mut SymbolTable,
    ) -> Result<Vec<(Symbol, Export)>, Error> {
        let reads = Reads { set: self, library };
        for (depth, modified) in self.modifiers.iter().enumerate() {
            let found = |&name: &Symbol| match reads.lookup(symbols, name, depth) {
                Some(_) => Ok(()),
                None => Err(Error::identifier_not_in_import_set(name, modified.inner)),
            };
            match &modified.modifier {
                Modifier::Only(names) | Modifier::Except(names) => {
                    names.iter().try_for_each(found)?
                }
                Modifier::Rename { outward, .. } => outward.keys().try_for_each(found)?,
                Modifier::Prefix(_) => {}
            }
        }
        let mut yielded = Vec::new();
        for (depth, modified) in self.modifiers.iter().enumerate() {
            let Modifier::Rename { outward, inward } = &modified.modifier else {
                continue;
            };
            for &name in inward.keys().filter(|name| !outward.contains_key(name)) {
                let Some(export) = reads.lookup(symbols, name, depth) else {
                    continue;
                };
                let export = export.clone();
                if let Some(name) = reads.outward(symbols, name, depth + 1, Pair::Displaced) {
                    yielded.push((name, export));
                }
            }
        }
        let outermost_only =
            self.modifiers
                .iter()
                .enumerate()
                .rev()
                .find_map(|(depth, modified)| match &modified.modifier {
                    Modifier::Only(names) => Some((depth, names)),
                    _ => None,
                });
        match outermost_only {
            Some((depth, names)) => {
                for &name in names {
                    let export = reads
                        .lookup(symbols, name, depth)
                        .expect("an only's identifiers are names of its set")
                        .clone();
                    if let Some(name) = reads.outward(symbols, name, depth + 1, Pair::Enumerated) {
                        yielded.push((name, export));
                    }
                }
            }
            None => {
                for (name, export) in library.exports() {
                    if let Some(name) = reads.outward(symbols, name, 0, Pair::Enumerated) {
                        yielded.push((name, export.clone()));
                    }
                }
            }
        }
        Ok(yielded)
    }
}

/// An import set's reads of the library it names.
#[derive(Clone, Copy)]
struct Reads<'a> {
    set: &'a ImportSet,
    library: &'a Library,
}

impl<'a> Reads<'a> {
    /// The modifiers of `modified` in order, each counted as a step of the
    /// library as a name passes it.
    fn passes(self, modified: &'a [Modified]) -> impl DoubleEndedIterator<Item = &'a Modifier> {
        #[cfg(test)]
        let steps = &self.library.stats.steps;
        modified.iter().map(move |modified| {
            #[cfg(test)]
            steps.set(steps.get() + 1);
            &modified.modifier
        })
    }

    /// What the library exports under the name that is `name` in the set
    /// the modifier at `depth` modifies, if any.
    fn lookup(self, symbols: &SymbolTable, mut name: Symbol, depth: usize) -> Option<&'a Export> {
        for modifier in self.passes(&self.set.modifiers[..depth]).rev() {
            name = match modifier {
                Modifier::Only(names) => names.contains(&name).then_some(name)?,
                Modifier::Except(names) => (!names.contains(&name)).then_some(name)?,
                Modifier::Prefix(prefix) => {
                    symbols.find(symbols.name(name).strip_prefix(&**prefix)?)?
                }
                Modifier::Rename { outward, inward } => match inward.get(&name) {
                    Some(&original) => original,
                    None if outward.contains_key(&name) => return None,
                    None => name,
                },
            };
        }
        self.library.export(name)
    }

    /// What `name`, a name of the set the modifier at `depth` modifies, is
    /// named in the whole set, `None` when a modifier from there on drops
    /// it or, for `pair` [`Pair::Enumerated`], displaces it.
    fn outward(
        self,
        symbols: &mut SymbolTable,
        mut name: Symbol,
        depth: usize,
        pair: Pair,
    ) -> Option<Symbol> {
        for modifier in self.passes(&self.set.modifiers[depth..]) {
            name = match modifier {
                Modifier::Only(names) => names.contains(&name).then_some(name)?,
                Modifier::Except(names) => (!names.contains(&name)).then_some(name)?,
                Modifier::Prefix(prefix) => {
                    let prefixed = format!("{prefix}{}", symbols.name(name));
                    symbols.intern(&prefixed)
                }
                Modifier::Rename { outward, inward } => match outward.get(&name) {
                    Some(&renamed) => renamed,
                    None if inward.contains_key(&name) && matches!(pair, Pair::Enumerated) => {
                        return None;
                    }
                    None => name,
                },
            };
        }
        Some(name)
    }
}

/// The symbols `listed` holds, `None` when one is no symbol.
fn identifiers(listed: &[Value]) -> Option<FxHashSet<Symbol>> {
    listed
        .iter()
        .map(|&element| match element {
            Value::Symbol(name) => Some(name),
            _ => None,
        })
        .collect()
}

/// The `rename` of the ⟨identifier1⟩ ⟨identifier2⟩ pairs `listed` holds,
/// `None` when one is no list of two symbols, or names an ⟨identifier1⟩ or
/// an ⟨identifier2⟩ another pair names too.
fn renames(heap: &Heap, listed: &[Value]) -> Option<Modifier> {
    let mut outward = FxHashMap::default();
    let mut inward = FxHashMap::default();
    for &pair in listed {
        let &[Value::Symbol(original), Value::Symbol(renamed)] =
            elements(heap, pair).ok()?.as_slice()
        else {
            return None;
        };
        let fresh = outward.insert(original, renamed).is_none()
            && inward.insert(renamed, original).is_none();
        fresh.then_some(())?;
    }
    Some(Modifier::Rename { outward, inward })
}

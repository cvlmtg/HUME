//! Forms under expansion.
//!
//! An [`Stx`] holds the reader's data as it is, so a subform the user wrote
//! keeps its pairs, and with them its span and its sharing. Structure an
//! expansion builds, and identifiers it inserts, live outside the heap, so
//! no inserted identifier is ever a runtime value. Expander code walks a
//! form only through the methods here, so a list the reader read and a list
//! an expansion built are walked alike, and it builds runtime data from a
//! form only through [`Stx::to_datum`].

use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::{iter, mem};

use rustc_hash::FxHashSet;

use super::Sight;
use super::core::Core;
use crate::heap::{Heap, HeapRef, PairHandle};
use crate::lists::{Step, Walk};
use crate::symbol::Symbol;
use crate::value::Value;

/// A form under expansion.
#[derive(Clone)]
pub(super) enum Stx {
    /// Reader data other than a symbol.
    Datum(Value),
    Identifier(Identifier),
    /// A list an expansion built, or the rest of one.
    List(ListSuffix),
    /// A vector an expansion built.
    Vector(Rc<StxVector>),
}

/// The items of a built list from `start` on, then what follows them. Every
/// rest of one list shares its storage.
#[derive(Clone)]
pub(super) struct ListSuffix {
    list: Rc<StxList>,
    /// Less than the number of items.
    start: usize,
}

/// The elements of a built list, then what follows them.
pub(super) struct StxList {
    /// Never empty.
    items: Vec<Stx>,
    /// The empty list for a proper list.
    tail: Stx,
    /// The length of the list, when it is known proper and acyclic: a
    /// list [`Stx::derived`] built.
    length: Option<usize>,
}

/// What follows some elements of a list that is proper and acyclic, with
/// how many elements it has. Only a walk that found the list so, the
/// expander's when it opens a list form, and the constructors here make
/// one.
#[derive(Clone)]
pub(super) struct ProperRest {
    list: Stx,
    length: usize,
}

impl ProperRest {
    /// The operands of the list form `form`, which a walk found proper and
    /// acyclic with `length` elements, its keyword the first.
    pub(super) fn operands(form: &Stx, heap: &Heap, length: usize) -> Self {
        Self {
            list: form.cdr(heap).expect("a list form has a keyword"),
            length: length - 1,
        }
    }

    /// The proper list of `items`.
    pub(super) fn of(items: Vec<Stx>) -> Self {
        let length = items.len();
        Self {
            list: Stx::proper(items),
            length,
        }
    }

    pub(super) fn list(&self) -> &Stx {
        &self.list
    }

    pub(super) fn is_empty(&self) -> bool {
        self.length == 0
    }

    /// How many elements there are.
    pub(super) fn len(&self) -> usize {
        self.length
    }

    /// The first element and what follows it, `None` when there are none.
    pub(super) fn split_first(&self, heap: &Heap) -> Option<(Stx, Self)> {
        let rest = Self {
            list: self.list.cdr(heap)?,
            length: self.length.checked_sub(1)?,
        };
        Some((self.list.car(heap)?, rest))
    }
}

/// The elements of a built vector.
pub(super) struct StxVector {
    items: Vec<Stx>,
}

/// A name as a form holds it: a symbol, or an identifier an expansion
/// inserted.
///
/// Two identifiers are equal when they are the same symbol or the same
/// insertion, so an inserted identifier never equals the symbol it is named
/// by.
#[derive(Clone)]
pub(crate) enum Identifier {
    Symbol(Symbol),
    Alias(Rc<Alias>),
}

/// An identifier an expansion inserted, named by `name`.
pub(crate) struct Alias {
    name: Identifier,
    pub(super) scope: AliasScope,
}

/// Where an inserted identifier is resolved.
pub(super) enum AliasScope {
    /// As its name is in sight of the scopes open where the expansion that
    /// inserted it was specified, and past them in the environment of the
    /// form that specified it. The identifier lives in a form compiled in
    /// that environment, or in a macro or a hidden binding of it, or of an
    /// environment that imports from it, directly or through others, and
    /// so keeps it alive. The handle needs no root of its own.
    Lexical(Sight),
    /// As its name is in the standard environment, past every local
    /// binding.
    Primitive,
    /// As the internal form `Core`, which no name binds.
    Internal(Core),
}

/// One element of a form's spine, with the pair that holds it when the
/// element is reader data.
pub(super) struct Element {
    pub(super) stx: Stx,
    pub(super) holder: Option<PairHandle>,
}

/// The elements of a form's spine, in order: a built list's items, then
/// those of its tail. The walk over reader pairs stops where it finds a
/// cycle, so it ends on every form.
pub(super) struct Spine<'h> {
    heap: &'h Heap,
    at: Cursor,
}

enum Cursor {
    Items {
        list: Rc<StxList>,
        next: usize,
    },
    /// Along the pairs of a reader spine.
    Pairs(Walk),
    /// The walk is over, ended by the form held here.
    End(Stx),
}

impl Stx {
    /// `value` as a form: a symbol is an identifier.
    pub(super) fn of(value: Value) -> Self {
        match value {
            Value::Symbol(symbol) => Self::Identifier(Identifier::Symbol(symbol)),
            value => Self::Datum(value),
        }
    }

    /// The two elements of a proper list of two, `None` for any other form.
    pub(super) fn two_elements(&self, heap: &Heap) -> Option<(Element, Element)> {
        let mut spine = self.spine(heap);
        let elements = (spine.next()?, spine.next()?);
        if spine.next().is_some() {
            return None;
        }
        spine.acyclic_rest()?.is_empty_list().then_some(elements)
    }

    /// The elements of the list or vector the form is, with what ends a
    /// list's spine; `None` for a circular list.
    pub(super) fn sequence(&self, heap: &Heap) -> Option<(Vec<Stx>, Option<Stx>)> {
        if let Some(elements) = self.elements(heap) {
            return Some((elements, None));
        }
        let mut spine = self.spine(heap);
        let elements = spine.by_ref().map(|element| element.stx).collect();
        Some((elements, Some(spine.acyclic_rest()?)))
    }

    /// The list of `items` followed by `tail`, which is `tail` itself when
    /// there are no items. A built list holds an item.
    pub(super) fn list(items: Vec<Self>, tail: Self) -> Self {
        if items.is_empty() {
            return tail;
        }
        Self::List(ListSuffix {
            list: Rc::new(StxList {
                items,
                tail,
                length: None,
            }),
            start: 0,
        })
    }

    /// The list of `keyword`, `items` and `rest`, which is proper, so the
    /// whole list is: the expander opens it without walking it again, and
    /// its head is a keyword no binding of the program shadows.
    pub(super) fn derived(keyword: InsertedKeyword, items: Vec<Self>, rest: ProperRest) -> Self {
        let items: Vec<Self> = iter::once(Self::Identifier(keyword.identifier()))
            .chain(items)
            .collect();
        let length = Some(items.len() + rest.length);
        Self::List(ListSuffix {
            list: Rc::new(StxList {
                items,
                tail: rest.list,
                length,
            }),
            start: 0,
        })
    }

    /// The identifier and the form of `(⟨identifier⟩ ⟨form⟩)`, `None` for
    /// any other form: a variable and its init, or a keyword and its
    /// transformer spec.
    pub(super) fn binding(&self, heap: &Heap) -> Option<(Identifier, Stx)> {
        let (name, bound) = self.two_elements(heap)?;
        Some((name.stx.identifier()?.clone(), bound.stx))
    }

    /// The form as a [`ProperRest`] of all its elements, `None` when it is
    /// no proper list.
    pub(super) fn proper_rest(&self, heap: &Heap) -> Option<ProperRest> {
        let length = self.length_if_proper(heap)?;
        Some(ProperRest {
            list: self.clone(),
            length,
        })
    }

    /// The length of the list, when [`Stx::derived`] built it.
    pub(super) fn known_length(&self) -> Option<usize> {
        match self {
            Self::List(suffix) => suffix.list.length.map(|length| length - suffix.start),
            Self::Datum(_) | Self::Identifier(_) | Self::Vector(_) => None,
        }
    }

    /// The proper list of `items`.
    pub(super) fn proper(items: Vec<Self>) -> Self {
        Self::list(items, Self::of(Value::EmptyList))
    }

    /// The vector of `items`.
    pub(super) fn vector(items: Vec<Self>) -> Self {
        Self::Vector(Rc::new(StxVector { items }))
    }

    pub(super) fn identifier(&self) -> Option<&Identifier> {
        match self {
            Self::Identifier(identifier) => Some(identifier),
            Self::Datum(_) | Self::List(_) | Self::Vector(_) => None,
        }
    }

    pub(super) fn is_empty_list(&self) -> bool {
        matches!(self, Self::Datum(Value::EmptyList))
    }

    /// The heap object reader data is, `None` for an immediate and for any
    /// other form.
    pub(super) fn object(&self) -> Option<HeapRef> {
        match self {
            Self::Datum(value) => HeapRef::of(*value),
            Self::Identifier(_) | Self::List(_) | Self::Vector(_) => None,
        }
    }

    /// The elements of a vector, `None` for any other form.
    pub(super) fn elements(&self, heap: &Heap) -> Option<Vec<Self>> {
        match self {
            Self::Datum(Value::Vector(vector)) => {
                Some(heap.vector(*vector).iter().copied().map(Self::of).collect())
            }
            Self::Vector(vector) => Some(vector.items.clone()),
            Self::Datum(_) | Self::Identifier(_) | Self::List(_) => None,
        }
    }

    /// The first element of a pair or a built list.
    pub(super) fn car(&self, heap: &Heap) -> Option<Self> {
        match self {
            Self::Datum(Value::Pair(pair)) => Some(Self::of(heap.car(*pair))),
            Self::List(suffix) => Some(suffix.list.items[suffix.start].clone()),
            Self::Datum(_) | Self::Identifier(_) | Self::Vector(_) => None,
        }
    }

    /// What follows the first element of a pair or a built list. The rest of
    /// a built list shares its items.
    pub(super) fn cdr(&self, heap: &Heap) -> Option<Self> {
        match self {
            Self::Datum(Value::Pair(pair)) => Some(Self::of(heap.cdr(*pair))),
            Self::List(suffix) => {
                let next = suffix.start + 1;
                Some(if next < suffix.list.items.len() {
                    Self::List(ListSuffix {
                        list: Rc::clone(&suffix.list),
                        start: next,
                    })
                } else {
                    suffix.list.tail.clone()
                })
            }
            Self::Datum(_) | Self::Identifier(_) | Self::Vector(_) => None,
        }
    }

    pub(super) fn spine<'h>(&self, heap: &'h Heap) -> Spine<'h> {
        Spine {
            heap,
            at: Cursor::at(self.clone()),
        }
    }

    /// The number of elements of a proper list, `None` for an improper or
    /// circular one and for any other form.
    pub(super) fn length_if_proper(&self, heap: &Heap) -> Option<usize> {
        let mut spine = self.spine(heap);
        let length = spine.by_ref().count();
        spine.rest().is_empty_list().then_some(length)
    }

    /// What `parse` makes of each element of a proper list, `None` when the
    /// form is not one or `parse` rejects an element.
    pub(super) fn proper_list_of<T>(
        &self,
        heap: &Heap,
        mut parse: impl FnMut(Stx) -> Option<T>,
    ) -> Option<Vec<T>> {
        let mut spine = self.spine(heap);
        let parsed: Option<Vec<T>> = spine.by_ref().map(|element| parse(element.stx)).collect();
        parsed.filter(|_| spine.rest().is_empty_list())
    }

    /// The runtime data the form stands for: reader data as it is, never
    /// copied, an identifier as the symbol it is named by, and a built list
    /// or vector as fresh pairs or a fresh vector. The walk keeps its
    /// pending work on a stack, so a list built to any depth converts in
    /// constant Rust stack.
    pub(super) fn to_datum(&self, heap: &mut Heap) -> Value {
        enum Work<'s> {
            Convert(&'s Stx),
            /// Cons the last `items` values under the tail value above them.
            Cons {
                items: usize,
            },
            /// Make a vector of the last `items` values.
            Vector {
                items: usize,
            },
        }
        let mut work = vec![Work::Convert(self)];
        let mut values = Vec::new();
        while let Some(next) = work.pop() {
            match next {
                Work::Convert(Self::Datum(value)) => values.push(*value),
                Work::Convert(Self::Identifier(identifier)) => {
                    values.push(Value::Symbol(identifier.plain()));
                }
                Work::Convert(Self::List(suffix)) => {
                    let items = &suffix.list.items[suffix.start..];
                    work.push(Work::Cons { items: items.len() });
                    work.push(Work::Convert(&suffix.list.tail));
                    work.extend(items.iter().rev().map(Work::Convert));
                }
                Work::Convert(Self::Vector(vector)) => {
                    work.push(Work::Vector {
                        items: vector.items.len(),
                    });
                    work.extend(vector.items.iter().rev().map(Work::Convert));
                }
                Work::Vector { items } => {
                    let elements = values.split_off(values.len() - items);
                    values.push(Value::Vector(heap.vector_of(elements.into_boxed_slice())));
                }
                Work::Cons { items } => {
                    let mut list = values.pop().expect("a built list's tail converted");
                    for _ in 0..items {
                        let item = values.pop().expect("a built list's items converted");
                        list = Value::Pair(heap.cons(item, list));
                    }
                    values.push(list);
                }
            }
        }
        let [value] = values[..] else {
            unreachable!("a conversion leaves one value");
        };
        value
    }
}

/// The list of the forms of `elements`, consecutive elements of one spine,
/// followed by `rest`, which ends that spine after them: the spine's own
/// pairs from the first element the reader read on.
pub(super) fn suffix(elements: &[Element], rest: &Stx) -> Stx {
    let built = elements
        .iter()
        .take_while(|element| element.holder.is_none())
        .count();
    let rest = elements
        .get(built)
        .and_then(|element| element.holder)
        .map_or_else(|| rest.clone(), |pair| Stx::of(Value::Pair(pair)));
    let items = elements[..built]
        .iter()
        .map(|element| element.stx.clone())
        .collect();
    Stx::list(items, rest)
}

impl StxList {
    /// Moves the items, and the tail when an expansion built it, to `into`.
    fn take_parts(&mut self, into: &mut Vec<Stx>) {
        into.append(&mut self.items);
        if matches!(self.tail, Stx::List(_) | Stx::Vector(_)) {
            into.push(mem::replace(&mut self.tail, Stx::Datum(Value::EmptyList)));
        }
    }
}

impl Drop for StxList {
    fn drop(&mut self) {
        let mut pending = Vec::new();
        self.take_parts(&mut pending);
        drop_built(pending);
    }
}

impl Drop for StxVector {
    fn drop(&mut self) {
        drop_built(mem::take(&mut self.items));
    }
}

/// Drops `pending`, and the built lists and vectors in it that no other form
/// shares, from a stack, so a form built to any depth drops in constant Rust
/// stack.
fn drop_built(mut pending: Vec<Stx>) {
    while let Some(stx) = pending.pop() {
        match stx {
            Stx::List(suffix) => {
                if let Some(mut list) = Rc::into_inner(suffix.list) {
                    list.take_parts(&mut pending);
                }
            }
            Stx::Vector(vector) => {
                if let Some(mut vector) = Rc::into_inner(vector) {
                    pending.append(&mut vector.items);
                }
            }
            Stx::Datum(_) | Stx::Identifier(_) => {}
        }
    }
}

impl Drop for Alias {
    /// Drops the aliases this one is named by in a loop, so a chain of any
    /// length drops in constant Rust stack. Each name is swapped for a plain
    /// symbol before its alias drops.
    fn drop(&mut self) {
        let mut name = mem::replace(&mut self.name, Identifier::Symbol(Symbol::QUOTE));
        while let Identifier::Alias(alias) = name {
            let Some(mut alias) = Rc::into_inner(alias) else {
                return;
            };
            name = mem::replace(&mut alias.name, Identifier::Symbol(Symbol::QUOTE));
        }
    }
}

impl Identifier {
    /// An identifier an expansion inserts for `name`, resolved as
    /// [`AliasScope::Primitive`].
    pub(super) fn primitive(name: Symbol) -> Self {
        Self::Alias(Rc::new(Alias {
            name: Self::Symbol(name),
            scope: AliasScope::Primitive,
        }))
    }

    /// An identifier a rewrite inserts for the internal form `core`.
    pub(super) fn internal(core: Core) -> Self {
        Self::Alias(Rc::new(Alias {
            name: Self::Symbol(core.keyword()),
            scope: AliasScope::Internal(core),
        }))
    }

    /// A fresh identifier an expansion inserts for `name`, resolved as
    /// [`AliasScope::Lexical`] in `sight`.
    pub(super) fn lexical(name: Self, sight: Sight) -> Self {
        Self::Alias(Rc::new(Alias {
            name,
            scope: AliasScope::Lexical(sight),
        }))
    }

    /// The symbol the identifier is named by, through every insertion: the
    /// name it prints as.
    pub(super) fn plain(&self) -> Symbol {
        let mut identifier = self;
        loop {
            match identifier {
                Self::Symbol(symbol) => return *symbol,
                Self::Alias(alias) => identifier = &alias.name,
            }
        }
    }
}

impl Alias {
    /// The identifier it was inserted for.
    pub(super) fn name(&self) -> &Identifier {
        &self.name
    }
}

impl PartialEq for Identifier {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Symbol(symbol), Self::Symbol(other)) => symbol == other,
            (Self::Alias(alias), Self::Alias(other)) => Rc::ptr_eq(alias, other),
            (Self::Symbol(_), Self::Alias(_)) | (Self::Alias(_), Self::Symbol(_)) => false,
        }
    }
}

impl Eq for Identifier {}

impl Hash for Identifier {
    fn hash<H: Hasher>(&self, state: &mut H) {
        mem::discriminant(self).hash(state);
        match self {
            Self::Symbol(symbol) => symbol.hash(state),
            Self::Alias(alias) => Rc::as_ptr(alias).hash(state),
        }
    }
}

impl Cursor {
    /// The walk of the spine `stx` starts.
    fn at(stx: Stx) -> Self {
        match stx {
            Stx::List(suffix) => Self::Items {
                list: suffix.list,
                next: suffix.start,
            },
            Stx::Datum(list @ Value::Pair(_)) => Self::Pairs(Walk::new(list)),
            rest => Self::End(rest),
        }
    }
}

impl Spine<'_> {
    /// Walks the rest of the spine and returns what ends it: the empty list
    /// for a proper list, the last cdr of an improper one, and a pair of the
    /// cycle of a circular one.
    pub(super) fn rest(mut self) -> Stx {
        loop {
            if let Cursor::End(rest) = self.at {
                return rest;
            }
            self.next();
        }
    }

    /// What [`Spine::rest`] returns, `None` for a circular spine.
    pub(super) fn acyclic_rest(self) -> Option<Stx> {
        match self.rest() {
            Stx::Datum(Value::Pair(_)) => None,
            rest => Some(rest),
        }
    }
}

/// The lists and vectors a walk over forms has open, each by its first
/// pair or by itself. R7RS §2.4: "It is an error for a ⟨program⟩ or
/// ⟨library⟩ to include circular references except in literals". A walk
/// that opens each list or vector it enters and walks a list's spine to an
/// acyclic rest meets every cycle: a cycle no spine closes runs through an
/// element that is a list or a vector the walk has open, and structure that
/// is only shared is never open twice.
#[derive(Default)]
pub(super) struct OpenObjects(FxHashSet<HeapRef>);

impl OpenObjects {
    /// Opens the list or vector `stx` is, when the reader read it, and
    /// returns its object, to close when the walk leaves it; `None` when it
    /// is already open, so the walk has met a cycle.
    pub(super) fn open(&mut self, stx: &Stx) -> Option<Option<HeapRef>> {
        let object = stx.object();
        object
            .is_none_or(|object| self.0.insert(object))
            .then_some(object)
    }

    /// Closes `object`, if there is one.
    pub(super) fn leave(&mut self, object: Option<HeapRef>) {
        if let Some(object) = object {
            self.0.remove(&object);
        }
    }
}

impl Iterator for Spine<'_> {
    type Item = Element;

    fn next(&mut self) -> Option<Element> {
        match &mut self.at {
            Cursor::Items { list, next } => {
                let stx = list.items[*next].clone();
                *next += 1;
                if *next == list.items.len() {
                    let tail = list.tail.clone();
                    self.at = Cursor::at(tail);
                }
                Some(Element { stx, holder: None })
            }
            Cursor::Pairs(walk) => match walk.next_inline(self.heap) {
                Step::Pair(holder) => Some(Element {
                    stx: Stx::of(self.heap.car(holder)),
                    holder: Some(holder),
                }),
                Step::End(rest) => {
                    self.at = Cursor::End(Stx::of(rest));
                    None
                }
                Step::Again(pair) => {
                    self.at = Cursor::End(Stx::Datum(Value::Pair(pair)));
                    None
                }
            },
            Cursor::End(_) => None,
        }
    }
}

/// The keyword a rewrite puts at the head of a list it builds with
/// [`Stx::derived`]: a name as the standard environment binds it, or an
/// internal form no name binds.
#[derive(Clone, Copy)]
pub(super) enum InsertedKeyword {
    Primitive(Symbol),
    Internal(Core),
}

impl InsertedKeyword {
    fn identifier(self) -> Identifier {
        match self {
            Self::Primitive(name) => Identifier::primitive(name),
            Self::Internal(core) => Identifier::internal(core),
        }
    }
}

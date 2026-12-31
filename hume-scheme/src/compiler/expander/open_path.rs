//! The open path: the forms being expanded, which a circular form meets.
//!
//! R7RS §2.4: "It is an error for a ⟨program⟩ or ⟨library⟩ to include
//! circular references except in literals." The expander keeps the open
//! path: reader pairs on the car and cdr links from the top-level form to
//! the form under expansion. A list form whose spine meets a pair on the
//! path, or repeats a pair of its own, is circular and malformed. For each
//! core form or application being expanded, the path holds its first pair
//! and every spine pair whose car has been or is being expanded. The pair
//! it skips holds what is not an expression: the variable of `set!` or
//! `define`, a `define`'s `(⟨variable⟩ . ⟨formals⟩)`, the formals of a
//! `lambda` or a `define-values`, the bindings of a `let-syntax` or
//! `letrec-syntax`, or the keyword and the transformer spec of a
//! `define-syntax`. A spine that meets that pair reaches through its cdr
//! the next pair on the path, if there is one. A transformer spec joins
//! the path by its own first pair while it compiles, and the macro compiler
//! rejects a spec with a cycle in it. A formals list that repeats a pair of
//! its own is malformed. For a derived form or a macro use the path holds
//! its first pair only, and a subform its rewrite or expansion moves into
//! the result joins by its own first pair. A form a body's scan consumes is
//! on the path while the scan reads the forms that stand for it, and again,
//! with the pair that holds it, while each init and expression among them
//! expands.
//! A list an expansion built holds no pair and is never circular, though
//! its tail may be reader pairs, which join the path as any spine's do. One
//! a rewrite builds with `Stx::derived`, whatever its keyword, is not
//! entered: its tail is the rest of a spine already found proper and
//! acyclic. A form shared
//! without a cycle is expanded once per occurrence.

use rustc_hash::{FxBuildHasher, FxHashSet};

use super::Expander;
use super::site::Site;
use super::stx::{Identifier, ProperRest, Stx};
use crate::error::Error;
use crate::heap::{Heap, HeapRef, PairHandle};

/// A list form [`OpenPath::enter`] put on the open path, which
/// [`OpenPath::leave`] takes off it: its spine, and its keyword when that
/// names a core form or a macro.
#[derive(Clone)]
pub(super) struct Entered {
    form: Stx,
    keyword: Option<Identifier>,
}

/// The open path, and the keywords of the forms on it.
pub(super) struct OpenPath {
    pairs: FxHashSet<HeapRef>,
    /// The keywords of the open core forms and macro uses, innermost last.
    keywords: Vec<Identifier>,
}

impl OpenPath {
    /// An empty path with room for `forms` open forms.
    pub(super) fn with_capacity(forms: usize) -> Self {
        Self {
            pairs: FxHashSet::with_capacity_and_hasher(forms, FxBuildHasher),
            keywords: Vec::new(),
        }
    }

    /// Puts `holder`, the spine pair whose car is expanded next, on the
    /// path. It leaves with the form whose spine it is in.
    pub(super) fn hold(&mut self, holder: PairHandle) {
        self.pairs.insert(holder.into());
    }

    /// Whether `keyword` heads a form on the path.
    pub(super) fn is_headed_by(&self, keyword: &Identifier) -> bool {
        self.keywords.contains(keyword)
    }

    /// The length of the list `form`, `None` when it is improper, with the
    /// form as it joined the open path: its first pair, when the reader read
    /// it, and its keyword, when `keyword` names one, stay on the path until
    /// [`OpenPath::leave`] takes them off. `None` when the list is circular
    /// or its spine meets the open path.
    pub(super) fn enter(
        &mut self,
        heap: &Heap,
        form: &Stx,
        keyword: Option<Identifier>,
    ) -> Option<(Option<usize>, Entered)> {
        let mut spine = form.spine(heap);
        let mut count = 0;
        let mut first = None;
        for element in spine.by_ref() {
            if let Some(pair) = element.holder {
                if self.pairs.contains(&pair.into()) {
                    return None;
                }
                if count == 0 {
                    first = Some(pair);
                }
            }
            count += 1;
        }
        let length = spine.acyclic_rest()?.is_empty_list().then_some(count);
        if let Some(first) = first {
            self.pairs.insert(first.into());
        }
        self.keywords.extend(keyword.clone());
        let entered = Entered {
            form: form.clone(),
            keyword,
        };
        Some((length, entered))
    }

    /// Puts `entered` back on the open path as [`OpenPath::enter`] put it
    /// there, after `holder`, the spine pair that holds it.
    pub(super) fn rejoin(&mut self, heap: &Heap, entered: &Entered, holder: Option<PairHandle>) {
        let first = entered
            .form
            .spine(heap)
            .next()
            .and_then(|element| element.holder);
        self.pairs
            .extend(holder.into_iter().chain(first).map(HeapRef::from));
        self.keywords.extend(entered.keyword.clone());
    }

    /// Takes `entered` off the open path, with every pair of its spine that
    /// joined it.
    pub(super) fn leave(&mut self, heap: &Heap, entered: &Entered) {
        for element in entered.form.spine(heap) {
            if let Some(pair) = element.holder {
                self.pairs.remove(&pair.into());
            }
        }
        if entered.keyword.is_some() {
            debug_assert!(
                self.keywords.last() == entered.keyword.as_ref(),
                "forms close in order"
            );
            self.keywords.pop();
        }
    }
}

impl Expander<'_> {
    /// Enters the macro use at `site`, which may be an improper list, on the
    /// open path as [`OpenPath::enter`] has it.
    pub(super) fn enter_use(
        &mut self,
        site: &Site,
        keyword: Option<Identifier>,
    ) -> Result<Entered, Error> {
        match self.path.enter(self.heap, &site.form, keyword) {
            Some((_, entered)) => Ok(entered),
            None => Err(self.malformed(site)),
        }
    }

    /// Enters the form at `site`, any list form but a macro use, on the open
    /// path as [`OpenPath::enter`] has it, unless a rewrite built it over a
    /// proper rest, and gives its operands, which are proper.
    pub(super) fn enter_form(
        &mut self,
        site: &Site,
        keyword: Option<Identifier>,
    ) -> Result<(Option<Entered>, ProperRest), Error> {
        // A list a rewrite built from a proper rest is proper and acyclic,
        // and its keyword is never a definition's variable, so it is opened
        // without being entered.
        if let Some(length) = site.form.known_length() {
            let operands = ProperRest::operands(&site.form, self.heap, length);
            return Ok((None, operands));
        }
        match self.path.enter(self.heap, &site.form, keyword) {
            Some((Some(length), entered)) => {
                let operands = ProperRest::operands(&site.form, self.heap, length);
                Ok((Some(entered), operands))
            }
            Some((None, _)) | None => Err(self.malformed(site)),
        }
    }
}

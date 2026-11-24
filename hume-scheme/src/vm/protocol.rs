//! Loop frames: how the VM carries out the [`Loop`] builtins, which call a
//! procedure for each element of their lists, strings or vectors.
//!
//! A loop frame's slots are the call's arguments, which nothing changes,
//! then a saved [`Walk`] of each list, then what the loop keeps between two
//! calls: `map`'s results so far as a saved [`Builder`], the pair or entry
//! under test for `member` and `assoc`, nothing for `for-each`, the round's
//! index for `string-for-each` and `vector-for-each`, and the round's index
//! then the result string or vector for `string-map` and `vector-map`. Above
//! them lie a call's operator and arguments while it runs, then its value.
//! All of them are plain values on the stack, so a collection roots them.

use super::room::{Place, Start};
use super::stacks::{Activation, Protocol};
use super::{Looping, Site, Vm};
use crate::builtin::Indexed;
use crate::chars::character;
use crate::code::{IndexedLoop, ListLoop, Loop, Sequence};
use crate::error::Error;
use crate::heap::{Heap, StringHandle, VectorHandle};
use crate::lists::{self, Builder, Step, Walk};
use crate::symbol::SymbolTable;
use crate::value::Value;

/// Where the slots of a loop frame lie on the stack.
pub(super) struct Layout {
    base: usize,
    kind: Loop,
    /// How many arguments the call passed.
    argc: usize,
}

impl Layout {
    pub(super) fn new(base: usize, looping: &Looping) -> Self {
        Self {
            base,
            kind: looping.kind,
            argc: looping.argc,
        }
    }

    /// How many lists, strings or vectors the call passed.
    fn sequences(&self) -> usize {
        match self.kind {
            Loop::List(ListLoop::Map | ListLoop::ForEach) | Loop::Indexed(..) => self.argc - 1,
            Loop::List(ListLoop::Member | ListLoop::Assoc) => 1,
        }
    }

    /// The stack index of the procedure the loop calls.
    fn procedure(&self) -> usize {
        match self.kind {
            Loop::List(ListLoop::Map | ListLoop::ForEach) | Loop::Indexed(..) => self.base,
            Loop::List(ListLoop::Member | ListLoop::Assoc) => self.base + 2,
        }
    }

    /// The stack index of the object `member` and `assoc` look for.
    fn object(&self) -> usize {
        self.base
    }

    /// The stack index of list, string or vector `index`.
    fn sequence(&self, index: usize) -> usize {
        self.base + 1 + index
    }

    /// The stack index of the first value of the saved walk of list
    /// `index`, which only a list loop keeps.
    fn position(&self, index: usize) -> usize {
        self.base + self.argc + index * Walk::SLOTS
    }

    /// The stack index of the first value the loop keeps between two calls,
    /// which is the round's index for a string or vector loop.
    fn kept(&self) -> usize {
        match self.kind {
            Loop::List(_) => self.position(self.sequences()),
            Loop::Indexed(..) => self.base + self.argc,
        }
    }

    /// The stack index of `string-map`'s result string or `vector-map`'s
    /// result vector.
    fn result(&self) -> usize {
        self.kept() + 1
    }

    /// The stack height while no call of the loop's runs.
    fn end(&self) -> usize {
        self.kept()
            + match self.kind {
                Loop::List(ListLoop::Map) => Builder::SLOTS,
                Loop::List(ListLoop::ForEach) => 0,
                Loop::List(ListLoop::Member | ListLoop::Assoc)
                | Loop::Indexed(_, IndexedLoop::ForEach) => 1,
                Loop::Indexed(_, IndexedLoop::Map) => 2,
            }
    }
}

impl Vm {
    /// Starts the loop frame of a call of `kind` whose `argc` arguments lie
    /// on top of the stack, as `start` admitted it, after pushing the start
    /// of its list walks and of what it keeps. `site` is the call, when the
    /// frame takes the place of the frame that made it. Raises when the
    /// procedure the loop calls is no procedure, or when a string or vector
    /// loop is passed something other than a string or vector, before any
    /// call.
    pub(super) fn loop_frame(
        &mut self,
        heap: &mut Heap,
        kind: Loop,
        argc: usize,
        site: Option<Site>,
        start: Start,
    ) -> Result<(), Error> {
        let looping = Looping { kind, argc, site };
        let layout = Layout::new(self.stacks.height() - argc, &looping);
        let procedure = self.stacks[layout.procedure()];
        if procedure.procedure().is_none() {
            return Err(Error::not_a_procedure(procedure));
        }
        match kind {
            Loop::List(_) => {
                for index in 0..layout.sequences() {
                    let list = self.stacks[layout.sequence(index)];
                    self.stacks.extend(Walk::new(list).save());
                }
            }
            Loop::Indexed(Sequence::String, _) => {
                self.narrow_sequences::<StringHandle>(&layout)?;
            }
            Loop::Indexed(Sequence::Vector, _) => {
                self.narrow_sequences::<VectorHandle>(&layout)?;
            }
        }
        match kind {
            Loop::List(ListLoop::Map) => self.stacks.extend(Builder::default().save()),
            Loop::List(ListLoop::ForEach) => {}
            Loop::List(ListLoop::Member | ListLoop::Assoc) => {
                self.stacks.push(Value::Bool(false));
            }
            Loop::Indexed(_, IndexedLoop::ForEach) => {
                self.stacks.push(Value::Fixnum(0));
            }
            Loop::Indexed(Sequence::String, IndexedLoop::Map) => {
                let result = heap.alloc_string(String::new());
                self.stacks
                    .extend([Value::Fixnum(0), Value::String(result)]);
            }
            Loop::Indexed(Sequence::Vector, IndexedLoop::Map) => {
                let Some(length) = (0..layout.sequences())
                    .map(|index| self.indexed::<VectorHandle>(&layout, index).length(heap))
                    .min()
                else {
                    unreachable!("a loop is passed at least one vector");
                };
                let result = heap.alloc_vector(vec![Value::Unspecified; length]);
                self.stacks
                    .extend([Value::Fixnum(0), Value::Vector(result)]);
            }
        }
        let activation = Activation::Protocol(Protocol::Loop(looping));
        self.start(layout.base, activation, start);
        Ok(())
    }

    /// Runs one round of the running frame, a loop frame laid out as
    /// `layout`: takes the value of the call the last round made, then ends
    /// the frame when that value or a list, string or vector ends the loop,
    /// or calls the procedure with the next element of each. §6.10: `map`
    /// and `for-each` stop "when the shortest list runs out", and "it is an
    /// error if all of them are circular"; `string-map` and
    /// `string-for-each` stop "when the shortest string runs out", and
    /// `string-map` raises when a call returns no character; `vector-map`
    /// and `vector-for-each` stop "when the shortest vector runs out". §6.4:
    /// `member` and `assoc` return the first sublist or entry for which
    /// `compare` returns true.
    pub(super) fn round(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        layout: Layout,
    ) -> Result<(), Error> {
        if self.stacks.height() > layout.end() {
            let value = self.stacks.pop();
            match layout.kind {
                Loop::List(ListLoop::Map) => {
                    let mut results = Builder::restore(self.values(layout.kept()));
                    results.push(heap, value);
                    self.store(layout.kept(), results.save());
                }
                Loop::List(ListLoop::ForEach) | Loop::Indexed(_, IndexedLoop::ForEach) => {}
                Loop::List(ListLoop::Member | ListLoop::Assoc) => {
                    if value.is_true() {
                        let [found] = self.values(layout.kept());
                        self.stacks.push(found);
                        self.stacks.end_keeping(1);
                        return Ok(());
                    }
                }
                Loop::Indexed(Sequence::String, IndexedLoop::Map) => {
                    let c = character(value)?;
                    let result = self.result_string(&layout);
                    heap.string_push(result, c);
                }
                Loop::Indexed(Sequence::Vector, IndexedLoop::Map) => {
                    let [round] = self.values(layout.kept());
                    let result = self.result_vector(&layout);
                    heap.vector_set(result, round.as_count() - 1, value)
                        .expect("a vector-map round writes within its result vector");
                }
            }
        }
        let callee = self.stacks.height();
        let procedure = self.stacks[layout.procedure()];
        self.stacks.push(procedure);
        let called = match layout.kind {
            Loop::List(kind) => self.push_elements(heap, &layout, kind)?,
            Loop::Indexed(Sequence::String, _) => self.push_indexed::<StringHandle>(heap, &layout),
            Loop::Indexed(Sequence::Vector, _) => self.push_indexed::<VectorHandle>(heap, &layout),
        };
        if !called {
            let value = self.exhausted(heap, &layout);
            self.stacks.push(value);
            self.stacks.end_keeping(1);
            return Ok(());
        }
        let argc = self.stacks.height() - callee - 1;
        self.call(heap, symbols, argc, Place::Above)
    }

    /// Pushes the arguments of a list loop's next call after its procedure:
    /// the object `member` and `assoc` look for, then the next element of
    /// each list. Returns false when a list ran out.
    fn push_elements(
        &mut self,
        heap: &mut Heap,
        layout: &Layout,
        kind: ListLoop,
    ) -> Result<bool, Error> {
        if let ListLoop::Member | ListLoop::Assoc = kind {
            let object = self.stacks[layout.object()];
            self.stacks.push(object);
        }
        let mut circular = true;
        for index in 0..layout.sequences() {
            let list = self.stacks[layout.sequence(index)];
            let mut walk = Walk::restore(self.values(layout.position(index)));
            let pair = match walk.next(heap) {
                Step::Pair(pair) => {
                    circular = false;
                    pair
                }
                Step::Again(pair) => pair,
                Step::End(tail) => {
                    lists::ended(list, tail)?;
                    return Ok(false);
                }
            };
            self.store(layout.position(index), walk.save());
            let item = match kind {
                ListLoop::Map | ListLoop::ForEach => heap.car(pair),
                ListLoop::Member => {
                    self.store(layout.kept(), [Value::Pair(pair)]);
                    heap.car(pair)
                }
                ListLoop::Assoc => {
                    let entry = lists::entry(heap, list, pair)?;
                    self.store(layout.kept(), [Value::Pair(entry)]);
                    heap.car(entry)
                }
            };
            self.stacks.push(item);
        }
        if circular {
            return Err(Error::circular_list(self.stacks[layout.sequence(0)]));
        }
        Ok(true)
    }

    /// Pushes element `k` of each string or vector, an `S`, of a loop's
    /// round `k` after its procedure, as the sequence is when the round
    /// starts. Returns false, with none pushed, when one has no element `k`.
    fn push_indexed<S: Indexed>(&mut self, heap: &Heap, layout: &Layout) -> bool {
        let [round] = self.values(layout.kept());
        let k = round.as_count();
        let arguments = self.stacks.height();
        for index in 0..layout.sequences() {
            let Some(element) = self.indexed::<S>(layout, index).get(heap, k) else {
                self.stacks.cut_values(arguments);
                return false;
            };
            self.stacks.push(element);
        }
        self.store(layout.kept(), [Value::count(k + 1)]);
        true
    }

    /// The value of a loop frame whose shortest list, string or vector ran
    /// out.
    fn exhausted(&self, heap: &mut Heap, layout: &Layout) -> Value {
        match layout.kind {
            Loop::List(ListLoop::Map) => {
                Builder::restore(self.values(layout.kept())).finish(heap, Value::EmptyList)
            }
            Loop::List(ListLoop::ForEach) | Loop::Indexed(_, IndexedLoop::ForEach) => {
                Value::Unspecified
            }
            Loop::List(ListLoop::Member | ListLoop::Assoc) => Value::Bool(false),
            Loop::Indexed(Sequence::String, IndexedLoop::Map) => {
                let result = self.result_string(layout);
                heap.string_shrink(result);
                Value::String(result)
            }
            Loop::Indexed(Sequence::Vector, IndexedLoop::Map) => {
                Value::Vector(self.result_vector(layout))
            }
        }
    }

    /// Raises when a string or vector of a loop laid out as `layout` is no
    /// `S`.
    fn narrow_sequences<S: Indexed>(&self, layout: &Layout) -> Result<(), Error> {
        for index in 0..layout.sequences() {
            S::narrow(self.stacks[layout.sequence(index)])?;
        }
        Ok(())
    }

    /// String or vector `index` of a loop over `S`s, which its frame
    /// narrowed.
    fn indexed<S: Indexed>(&self, layout: &Layout, index: usize) -> S {
        S::narrow(self.stacks[layout.sequence(index)])
            .expect("an indexed loop's frame narrowed its strings or vectors")
    }

    /// The result vector `vector-map` fills.
    fn result_vector(&self, layout: &Layout) -> VectorHandle {
        let Value::Vector(result) = self.stacks[layout.result()] else {
            unreachable!("vector-map keeps its result vector");
        };
        result
    }

    /// The result string `string-map` builds.
    fn result_string(&self, layout: &Layout) -> StringHandle {
        let Value::String(result) = self.stacks[layout.result()] else {
            unreachable!("string-map keeps its result string");
        };
        result
    }

    /// The `N` values of the stack from index `at`.
    pub(super) fn values<const N: usize>(&self, at: usize) -> [Value; N] {
        std::array::from_fn(|offset| self.stacks[at + offset])
    }

    /// Replaces the `N` values of the stack from index `at` with `values`.
    fn store<const N: usize>(&mut self, at: usize, values: [Value; N]) {
        self.stacks.values_mut()[at..at + N].copy_from_slice(&values);
    }
}

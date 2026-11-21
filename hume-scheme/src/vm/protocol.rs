//! Loop frames: how the VM carries out the [`Loop`] builtins, which call a
//! procedure for each element of their lists.
//!
//! A loop frame's slots are the call's arguments, which nothing changes,
//! then a saved [`Walk`] of each list, then what the loop keeps between
//! two calls: `map`'s results so far as a saved [`Builder`], the pair or
//! entry under test for `member` and `assoc`, nothing for `for-each`.
//! Above them lie a call's operator and arguments while it runs, then its
//! value. All of them are plain values on the stack, so a collection roots
//! them.

use super::{Activation, Frame, Looping, Site, Vm, pop};
use crate::code::Loop;
use crate::error::Error;
use crate::heap::{Heap, Variable};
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

    /// How many lists the call passed.
    fn lists(&self) -> usize {
        match self.kind {
            Loop::Map | Loop::ForEach => self.argc - 1,
            Loop::Member | Loop::Assoc => 1,
        }
    }

    /// The stack index of the procedure the loop calls.
    fn procedure(&self) -> usize {
        match self.kind {
            Loop::Map | Loop::ForEach => self.base,
            Loop::Member | Loop::Assoc => self.base + 2,
        }
    }

    /// The stack index of the object `member` and `assoc` look for.
    fn object(&self) -> usize {
        self.base
    }

    /// The stack index of list `index`.
    fn list(&self, index: usize) -> usize {
        self.base + 1 + index
    }

    /// The stack index of the first value of list `index`'s saved walk.
    fn walk(&self, index: usize) -> usize {
        self.base + self.argc + index * Walk::SLOTS
    }

    /// The stack index of the first value the loop keeps between two calls.
    fn kept(&self) -> usize {
        self.walk(self.lists())
    }

    /// The stack height while no call of the loop's runs.
    fn end(&self) -> usize {
        self.kept()
            + match self.kind {
                Loop::Map => Builder::SLOTS,
                Loop::ForEach => 0,
                Loop::Member | Loop::Assoc => 1,
            }
    }
}

impl Vm {
    /// The loop frame of a call of `kind` whose `argc` arguments lie on top
    /// of the stack, after pushing the start of its walks and of what it
    /// keeps. `site` is the call, when the frame takes the place of the
    /// frame that made it. Raises when the procedure the loop calls is no
    /// procedure.
    pub(super) fn loop_frame(
        &mut self,
        heap: &Heap,
        kind: Loop,
        argc: usize,
        site: Option<Site>,
    ) -> Result<Frame, Error> {
        let looping = Looping { kind, argc, site };
        let layout = Layout::new(self.stack.len() - argc, &looping);
        let procedure = self.stack[layout.procedure()].get(heap);
        if procedure.procedure().is_none() {
            return Err(Error::not_a_procedure(procedure));
        }
        for index in 0..layout.lists() {
            let list = self.stack[layout.list(index)].get(heap);
            self.stack
                .extend(Walk::new(list).save().map(Variable::Value));
        }
        match kind {
            Loop::Map => self
                .stack
                .extend(Builder::default().save().map(Variable::Value)),
            Loop::ForEach => {}
            Loop::Member | Loop::Assoc => self.stack.push(Variable::Value(Value::Bool(false))),
        }
        Ok(Frame {
            base: layout.base,
            activation: Activation::Loop(looping),
        })
    }

    /// Runs one round of the running frame, a loop frame laid out as
    /// `layout`: takes the value of the call the last round made, then ends
    /// the frame when that value or a list ends the loop, or calls the
    /// procedure with the next element of each list. Returns whether the
    /// frame ended and was the last one. §6.10: `map` and `for-each` stop
    /// "when the shortest list runs out", and "it is an error if all of
    /// them are circular". §6.4: `member` and `assoc` return the first
    /// sublist or entry for which `compare` returns true.
    pub(super) fn round(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        layout: Layout,
    ) -> Result<bool, Error> {
        if self.stack.len() > layout.end() {
            let value = pop(&mut self.stack).get(heap);
            match layout.kind {
                Loop::Map => {
                    let mut results = Builder::restore(self.values(heap, layout.kept()));
                    results.push(heap, value);
                    self.store(layout.kept(), results.save());
                }
                Loop::ForEach => {}
                Loop::Member | Loop::Assoc => {
                    if value.is_true() {
                        let [found] = self.values(heap, layout.kept());
                        self.stack.push(Variable::Value(found));
                        return Ok(self.end_frame(heap));
                    }
                }
            }
        }
        let callee = self.stack.len();
        let procedure = self.stack[layout.procedure()].get(heap);
        self.stack.push(Variable::Value(procedure));
        if let Loop::Member | Loop::Assoc = layout.kind {
            let object = self.stack[layout.object()];
            self.stack.push(object);
        }
        let mut circular = true;
        for index in 0..layout.lists() {
            let list = self.stack[layout.list(index)].get(heap);
            let mut walk = Walk::restore(self.values(heap, layout.walk(index)));
            let pair = match walk.next(heap) {
                Step::Pair(pair) => {
                    circular = false;
                    pair
                }
                Step::Again(pair) => pair,
                Step::End(tail) => {
                    lists::ended(list, tail)?;
                    let value = match layout.kind {
                        Loop::Map => Builder::restore(self.values(heap, layout.kept()))
                            .finish(heap, Value::EmptyList),
                        Loop::ForEach => Value::Unspecified,
                        Loop::Member | Loop::Assoc => Value::Bool(false),
                    };
                    self.stack.push(Variable::Value(value));
                    return Ok(self.end_frame(heap));
                }
            };
            self.store(layout.walk(index), walk.save());
            let item = match layout.kind {
                Loop::Map | Loop::ForEach => heap.car(pair),
                Loop::Member => {
                    self.store(layout.kept(), [Value::Pair(pair)]);
                    heap.car(pair)
                }
                Loop::Assoc => {
                    let entry = lists::entry(heap, list, pair)?;
                    self.store(layout.kept(), [Value::Pair(entry)]);
                    heap.car(entry)
                }
            };
            self.stack.push(Variable::Value(item));
        }
        if circular {
            return Err(Error::circular_list(self.stack[layout.list(0)].get(heap)));
        }
        let argc = self.stack.len() - callee - 1;
        self.apply(heap, symbols, argc)?;
        Ok(false)
    }

    /// The `N` values of the stack from index `at`.
    fn values<const N: usize>(&self, heap: &Heap, at: usize) -> [Value; N] {
        std::array::from_fn(|offset| self.stack[at + offset].get(heap))
    }

    /// Replaces the `N` values of the stack from index `at` with `values`.
    fn store<const N: usize>(&mut self, at: usize, values: [Value; N]) {
        for (slot, value) in self.stack[at..at + N].iter_mut().zip(values) {
            *slot = Variable::Value(value);
        }
    }
}

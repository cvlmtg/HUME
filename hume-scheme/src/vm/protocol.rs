//! Loop frames: how the VM carries out the [`Loop`] builtins, which call a
//! procedure for each element of their lists or strings.
//!
//! A loop frame's slots are the call's arguments, which nothing changes,
//! then a saved [`Walk`] of each list, then what the loop keeps between two
//! calls: `map`'s results so far as a saved [`Builder`], the pair or entry
//! under test for `member` and `assoc`, nothing for `for-each`, the round's
//! index for `string-for-each`, and the round's index then the result string
//! for `string-map`. Above them lie a call's operator and arguments while it
//! runs, then its value. All of them are plain values on the stack, so a
//! collection roots them.

use super::{Activation, Frame, Looping, Site, Vm, pop};
use crate::chars::character;
use crate::code::{ListLoop, Loop, StringLoop};
use crate::error::Error;
use crate::heap::{Heap, StringHandle, Variable};
use crate::lists::{self, Builder, Step, Walk};
use crate::strings;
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

    /// How many lists or strings the call passed.
    fn sequences(&self) -> usize {
        match self.kind {
            Loop::List(ListLoop::Map | ListLoop::ForEach) | Loop::String(_) => self.argc - 1,
            Loop::List(ListLoop::Member | ListLoop::Assoc) => 1,
        }
    }

    /// The stack index of the procedure the loop calls.
    fn procedure(&self) -> usize {
        match self.kind {
            Loop::List(ListLoop::Map | ListLoop::ForEach) | Loop::String(_) => self.base,
            Loop::List(ListLoop::Member | ListLoop::Assoc) => self.base + 2,
        }
    }

    /// The stack index of the object `member` and `assoc` look for.
    fn object(&self) -> usize {
        self.base
    }

    /// The stack index of list or string `index`.
    fn sequence(&self, index: usize) -> usize {
        self.base + 1 + index
    }

    /// The stack index of the first value of the saved walk of list
    /// `index`, which only a list loop keeps.
    fn position(&self, index: usize) -> usize {
        self.base + self.argc + index * Walk::SLOTS
    }

    /// The stack index of the first value the loop keeps between two calls,
    /// which is the round's index for a string loop.
    fn kept(&self) -> usize {
        match self.kind {
            Loop::List(_) => self.position(self.sequences()),
            Loop::String(_) => self.base + self.argc,
        }
    }

    /// The stack index of `string-map`'s result string.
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
                | Loop::String(StringLoop::ForEach) => 1,
                Loop::String(StringLoop::Map) => 2,
            }
    }
}

impl Vm {
    /// The loop frame of a call of `kind` whose `argc` arguments lie on top
    /// of the stack, after pushing the start of its list walks and of what
    /// it keeps. `site` is the call, when the frame takes the place of
    /// the frame that made it. Raises when the procedure the loop calls is
    /// no procedure, or when a string loop is passed something other than a
    /// string, before any call.
    pub(super) fn loop_frame(
        &mut self,
        heap: &mut Heap,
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
        match kind {
            Loop::List(_) => {
                for index in 0..layout.sequences() {
                    let list = self.stack[layout.sequence(index)].get(heap);
                    self.stack
                        .extend(Walk::new(list).save().map(Variable::Value));
                }
            }
            Loop::String(_) => {
                for index in 0..layout.sequences() {
                    strings::string(self.stack[layout.sequence(index)].get(heap))?;
                }
            }
        }
        match kind {
            Loop::List(ListLoop::Map) => self
                .stack
                .extend(Builder::default().save().map(Variable::Value)),
            Loop::List(ListLoop::ForEach) => {}
            Loop::List(ListLoop::Member | ListLoop::Assoc) => {
                self.stack.push(Variable::Value(Value::Bool(false)));
            }
            Loop::String(StringLoop::ForEach) => self.stack.push(Variable::Value(Value::Fixnum(0))),
            Loop::String(StringLoop::Map) => {
                let result = heap.alloc_string(String::new());
                self.stack
                    .extend([Value::Fixnum(0), Value::String(result)].map(Variable::Value));
            }
        }
        Ok(Frame {
            base: layout.base,
            activation: Activation::Loop(looping),
        })
    }

    /// Runs one round of the running frame, a loop frame laid out as
    /// `layout`: takes the value of the call the last round made, then ends
    /// the frame when that value or a list or string ends the loop, or calls
    /// the procedure with the next element of each. Returns whether the
    /// frame ended and was the last one. §6.10: `map` and `for-each` stop
    /// "when the shortest list runs out", and "it is an error if all of
    /// them are circular"; `string-map` and `string-for-each` stop "when the
    /// shortest string runs out", and `string-map` raises when a call
    /// returns no character. §6.4: `member` and `assoc` return the first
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
                Loop::List(ListLoop::Map) => {
                    let mut results = Builder::restore(self.values(heap, layout.kept()));
                    results.push(heap, value);
                    self.store(layout.kept(), results.save());
                }
                Loop::List(ListLoop::ForEach) | Loop::String(StringLoop::ForEach) => {}
                Loop::List(ListLoop::Member | ListLoop::Assoc) => {
                    if value.is_true() {
                        let [found] = self.values(heap, layout.kept());
                        self.stack.push(Variable::Value(found));
                        return Ok(self.end_frame(heap));
                    }
                }
                Loop::String(StringLoop::Map) => {
                    let c = character(value)?;
                    let result = self.result_string(heap, &layout);
                    heap.string_push(result, c);
                }
            }
        }
        let callee = self.stack.len();
        let procedure = self.stack[layout.procedure()].get(heap);
        self.stack.push(Variable::Value(procedure));
        let called = match layout.kind {
            Loop::List(kind) => self.push_elements(heap, &layout, kind)?,
            Loop::String(_) => self.push_characters(heap, &layout),
        };
        if !called {
            let value = self.exhausted(heap, &layout);
            self.stack.push(Variable::Value(value));
            return Ok(self.end_frame(heap));
        }
        let argc = self.stack.len() - callee - 1;
        self.apply(heap, symbols, argc)?;
        Ok(false)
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
            let object = self.stack[layout.object()];
            self.stack.push(object);
        }
        let mut circular = true;
        for index in 0..layout.sequences() {
            let list = self.stack[layout.sequence(index)].get(heap);
            let mut walk = Walk::restore(self.values(heap, layout.position(index)));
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
            self.stack.push(Variable::Value(item));
        }
        if circular {
            return Err(Error::circular_list(
                self.stack[layout.sequence(0)].get(heap),
            ));
        }
        Ok(true)
    }

    /// Pushes character `k` of each string of a string loop's round `k`
    /// after its procedure, as the text is when the round starts. Returns
    /// false when a string has no character `k`.
    fn push_characters(&mut self, heap: &Heap, layout: &Layout) -> bool {
        let [round] = self.values(heap, layout.kept());
        let k = round.as_count();
        if (0..layout.sequences())
            .any(|index| heap.string(self.string(heap, layout, index)).char_count() <= k)
        {
            return false;
        }
        for index in 0..layout.sequences() {
            let c = heap.string(self.string(heap, layout, index)).char_at(k);
            self.stack.push(Variable::Value(Value::Char(c)));
        }
        self.store(layout.kept(), [Value::count(k + 1)]);
        true
    }

    /// The value of a loop frame whose shortest list or string ran out.
    fn exhausted(&self, heap: &mut Heap, layout: &Layout) -> Value {
        match layout.kind {
            Loop::List(ListLoop::Map) => {
                Builder::restore(self.values(heap, layout.kept())).finish(heap, Value::EmptyList)
            }
            Loop::List(ListLoop::ForEach) | Loop::String(StringLoop::ForEach) => Value::Unspecified,
            Loop::List(ListLoop::Member | ListLoop::Assoc) => Value::Bool(false),
            Loop::String(StringLoop::Map) => {
                let result = self.result_string(heap, layout);
                heap.string_shrink(result);
                Value::String(result)
            }
        }
    }

    /// String `index` of a string loop, which its frame narrowed.
    fn string(&self, heap: &Heap, layout: &Layout, index: usize) -> StringHandle {
        let Value::String(string) = self.stack[layout.sequence(index)].get(heap) else {
            unreachable!("a string loop's frame holds strings");
        };
        string
    }

    /// The result string `string-map` builds.
    fn result_string(&self, heap: &Heap, layout: &Layout) -> StringHandle {
        let Value::String(result) = self.stack[layout.result()].get(heap) else {
            unreachable!("string-map keeps its result string");
        };
        result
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

//! The VM's four stacks: the values, which hold each frame's slots from its
//! base on with its operator just below; the frames, one record per active
//! call, which a copy reads whole; and beside them, in frame order, the
//! cells of each closure frame and the activation of each frame that is no
//! closure frame. Only [`Stacks`] changes their lengths, so the four stay
//! in step: the values above a frame's start are its own and those of the
//! frames above it, the protocol activations are those of the protocol
//! frames, the one of a frame is at the index the frame names, and a
//! frame's cells start at the index it names and end where the next
//! frame's start. Ending or cutting frames cuts the other three with them,
//! and a change of the values' length inside the running frame stays at or
//! above its base.

use std::ops::{Index, IndexMut, Range};

use super::control::Controlling;
use super::evaluation::Evaluating;
use super::{Looping, Running, Site, location};
use crate::error::Location;
use crate::heap::{Heap, Variable};
use crate::value::Value;

#[cfg(test)]
mod tests;

/// One active call.
#[derive(Clone, Copy)]
pub(super) struct Frame {
    /// The value index of slot 0.
    pub(super) base: usize,
    /// The index of cell 0 among the cells.
    pub(super) cells: usize,
    pub(super) kind: Kind,
}

const _: () = assert!(
    std::mem::size_of::<Frame>() == 48,
    "a frame keeps its size: what a frame kind keeps past it goes in slots or in its activation"
);

impl Frame {
    /// The stack height before the frame began: its operator's index.
    pub(super) fn start(self) -> usize {
        self.base - 1
    }
}

impl Index<usize> for Stacks {
    type Output = Value;

    /// The value at the stack index `index`.
    fn index(&self, index: usize) -> &Value {
        &self.values[index]
    }
}

impl IndexMut<usize> for Stacks {
    fn index_mut(&mut self, index: usize) -> &mut Value {
        &mut self.values[index]
    }
}

/// What a frame runs, as the frames keep it.
#[derive(Clone, Copy)]
pub(super) enum Kind {
    Closure(Running),
    /// A loop, control or evaluation frame, whose activation the stacks
    /// keep beside it.
    Protocol(ProtocolIndex),
}

/// The index of a protocol frame's activation among the protocol
/// activations, which only [`Stacks`] gives out.
#[derive(Clone, Copy)]
pub(super) struct ProtocolIndex(usize);

/// What a frame runs, as it starts: a closure frame with its count of
/// cells, or a protocol frame, which has none.
pub(super) enum Activation {
    Closure(Running, usize),
    Protocol(Protocol),
}

/// The activation of a frame that is no closure frame.
pub(super) enum Protocol {
    Loop(Looping),
    Control(Controlling),
    Evaluating(Box<Evaluating>),
}

/// A frame and its activation, borrowed from the stacks.
pub(super) enum View<'a> {
    Closure(Running),
    Loop(&'a Looping),
    Control(&'a Controlling),
    Evaluating(&'a Evaluating),
}

#[derive(Default)]
pub(super) struct Stacks {
    values: Vec<Value>,
    frames: Vec<Frame>,
    cells: Vec<Variable>,
    protocols: Vec<Protocol>,
}

impl Stacks {
    /// The activations of the protocol frames, from the outermost.
    pub(super) fn protocols(&self) -> &[Protocol] {
        &self.protocols
    }

    /// How many frames are active.
    pub(super) fn frame_count(&self) -> usize {
        self.frames.len()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.values.is_empty()
            && self.frames.is_empty()
            && self.cells.is_empty()
            && self.protocols.is_empty()
    }

    /// The values, from the outermost frame's.
    pub(super) fn values(&self) -> &[Value] {
        &self.values
    }

    pub(super) fn values_mut(&mut self) -> &mut [Value] {
        &mut self.values
    }

    /// How many values there are.
    pub(super) fn height(&self) -> usize {
        self.values.len()
    }

    pub(super) fn push(&mut self, value: Value) {
        self.values.push(value);
    }

    pub(super) fn extend(&mut self, values: impl IntoIterator<Item = Value>) {
        self.values.extend(values);
    }

    /// Takes the top value off.
    pub(super) fn pop(&mut self) -> Value {
        let value = self.values.pop().expect("code pops only what it pushed");
        self.debug_assert_above_floor(self.values.len());
        value
    }

    /// Takes the value at `index` out, which moves those above it down.
    pub(super) fn remove(&mut self, index: usize) -> Value {
        self.debug_assert_above_floor(index);
        self.values.remove(index)
    }

    /// Drops the values from `height` on.
    pub(super) fn cut_values(&mut self, height: usize) {
        self.debug_assert_above_floor(height);
        self.values.truncate(height);
    }

    /// Sets the values' height to `height`, filling new values with the
    /// unspecified value.
    pub(super) fn open_window(&mut self, height: usize) {
        self.debug_assert_above_floor(height);
        self.values.resize(height, Value::Unspecified);
    }

    /// Checks that `height` leaves the running frame's slots in place.
    fn debug_assert_above_floor(&self, height: usize) {
        debug_assert!(
            height >= self.frames.last().map_or(0, |frame| frame.base),
            "values change only above the running frame's base"
        );
    }

    /// The frame at `index`, counted from the outermost.
    pub(super) fn frame(&self, index: usize) -> Frame {
        self.frames[index]
    }

    /// The cells of every closure frame, from the outermost frame's.
    pub(super) fn cells(&self) -> &[Variable] {
        &self.cells
    }

    pub(super) fn cells_mut(&mut self) -> &mut [Variable] {
        &mut self.cells
    }

    /// The running frame.
    #[inline(always)]
    pub(super) fn top(&self) -> Option<Frame> {
        self.frames.last().copied()
    }

    /// The frame at `index`, counted from the outermost, if that many are
    /// active.
    pub(super) fn get(&self, index: usize) -> Option<Frame> {
        self.frames.get(index).copied()
    }

    /// `frame`, a frame of this stack, with its activation.
    pub(super) fn view(&self, frame: Frame) -> View<'_> {
        match frame.kind {
            Kind::Closure(running) => View::Closure(running),
            Kind::Protocol(ProtocolIndex(index)) => match &self.protocols[index] {
                Protocol::Loop(looping) => View::Loop(looping),
                Protocol::Control(controlling) => View::Control(controlling),
                Protocol::Evaluating(evaluating) => View::Evaluating(evaluating),
            },
        }
    }

    /// The frame at `index` with its activation.
    pub(super) fn view_at(&self, index: usize) -> Option<View<'_>> {
        self.get(index).map(|frame| self.view(frame))
    }

    /// The activation of the running frame when it is a closure frame.
    #[inline(always)]
    pub(super) fn running_closure(&mut self) -> Option<&mut Running> {
        match self.frames.last_mut() {
            Some(Frame {
                kind: Kind::Closure(running),
                ..
            }) => Some(running),
            Some(Frame {
                kind: Kind::Protocol(_),
                ..
            })
            | None => None,
        }
    }

    /// The activation of the running frame when it is a protocol frame,
    /// the last of the protocol activations.
    pub(super) fn running_protocol(&mut self) -> Option<&mut Protocol> {
        self.running_protocol_and_values().0
    }

    /// The activation [`Stacks::running_protocol`] gives, with the values,
    /// which a round reads while it changes the activation.
    pub(super) fn running_protocol_and_values(&mut self) -> (Option<&mut Protocol>, &[Value]) {
        let protocol = match self.frames.last() {
            Some(Frame {
                kind: Kind::Protocol(_),
                ..
            }) => self.protocols.last_mut(),
            Some(Frame {
                kind: Kind::Closure(_),
                ..
            })
            | None => None,
        };
        (protocol, &self.values)
    }

    /// Starts a frame whose slot 0 is at the value index `base` above the
    /// running frame, with its cells unassigned.
    #[inline(always)]
    pub(super) fn push_frame(&mut self, base: usize, activation: Activation) {
        let cells = self.cells.len();
        let kind = match activation {
            Activation::Closure(running, count) => {
                self.cells.resize(cells + count, Variable::Unassigned);
                Kind::Closure(running)
            }
            Activation::Protocol(protocol) => {
                self.protocols.push(protocol);
                Kind::Protocol(ProtocolIndex(self.protocols.len() - 1))
            }
        };
        self.frames.push(Frame { base, cells, kind });
    }

    /// Takes the running frame off the frames, its cells and its
    /// activation, and returns it. Its values stay.
    #[inline(always)]
    fn pop_frame(&mut self) -> Frame {
        let frame = self.frames.pop().expect("a running VM has a frame");
        self.cells.truncate(frame.cells);
        if let Kind::Protocol(_) = frame.kind {
            self.protocols.pop();
        }
        frame
    }

    /// Ends the running frame with `value`, which takes its operator's
    /// index.
    #[inline(always)]
    pub(super) fn end_with(&mut self, value: Value) {
        let frame = self.pop_frame();
        self.values.truncate(frame.start());
        self.values.push(value);
    }

    /// Ends the running frame with the top `count` values, which move down
    /// to its operator's index on.
    pub(super) fn end_keeping(&mut self, count: usize) {
        let start = self.pop_frame().start();
        let height = self.values.len();
        self.move_down(height - count..height, start);
    }

    /// Puts the frame of `activation`, whose operator lies above the
    /// running frame's slots with its slot 0 at `base`, in place of the
    /// running frame: drops those slots, which moves the new frame's own
    /// values down onto them.
    pub(super) fn replace_top(&mut self, base: usize, activation: Activation) {
        let start = self.pop_frame().start();
        let operator_at = base - 1;
        self.move_down(operator_at..self.values.len(), start);
        self.push_frame(base - (operator_at - start), activation);
    }

    /// Starts the running frame, a closure frame whose window is open, over
    /// with the values in `arguments` as its arguments: they move down to
    /// its base, the rest of its slots become unspecified and its cells
    /// unassigned, as those of a frame that starts are.
    pub(super) fn rerun(&mut self, arguments: Range<usize>) {
        let frame = *self.frames.last().expect("a running VM has a frame");
        debug_assert!(frame.base < arguments.start, "arguments move down");
        let end = frame.base + arguments.len();
        for (offset, index) in arguments.enumerate() {
            self.values[frame.base + offset] = self.values[index];
        }
        self.values[end..].fill(Value::Unspecified);
        self.cells[frame.cells..].fill(Variable::Unassigned);
    }

    /// Cuts the stacks back to their outermost `len` frames, and moves the
    /// values in `kept`, which lie in the frames cut, down to where the
    /// first of them started. An empty `kept` keeps none.
    pub(super) fn cut_keeping(&mut self, len: usize, kept: Range<usize>) {
        let Some(&first_cut) = self.frames.get(len) else {
            return;
        };
        self.move_down(kept, first_cut.start());
        self.cells.truncate(first_cut.cells);
        let protocol = self.frames[len..]
            .iter()
            .find_map(|frame| match frame.kind {
                Kind::Protocol(ProtocolIndex(index)) => Some(index),
                Kind::Closure(_) => None,
            });
        if let Some(index) = protocol {
            self.protocols.truncate(index);
        }
        self.frames.truncate(len);
    }

    /// Moves the values in `kept` down to the stack index `to` on, and
    /// drops every value above them.
    fn move_down(&mut self, kept: Range<usize>, to: usize) {
        debug_assert!(to <= kept.start, "values move down");
        let height = to + kept.len();
        // By element: the count is most often one, which `copy_within`
        // measures slower for.
        for (offset, index) in kept.enumerate() {
            self.values[to + offset] = self.values[index];
        }
        self.values.truncate(height);
    }

    pub(super) fn clear(&mut self) {
        self.values.clear();
        self.frames.clear();
        self.cells.clear();
        self.protocols.clear();
    }

    /// Every frame, from the outermost.
    pub(super) fn iter(&self) -> impl Iterator<Item = Frame> + '_ {
        self.frames.iter().copied()
    }

    /// The call a frame that takes the place of `frame` is at: a closure
    /// frame's instruction in progress, or the call a loop, control or
    /// evaluation frame took the place of, if any.
    pub(super) fn site(&self, frame: Frame, heap: &Heap) -> Option<Site> {
        match self.view(frame) {
            View::Closure(running) => Some(Site {
                code: running.code(heap).clone(),
                pc: running.pc,
            }),
            View::Loop(Looping { site, .. }) | View::Control(Controlling { site, .. }) => {
                site.clone()
            }
            View::Evaluating(evaluating) => evaluating.site(),
        }
    }

    /// The backtrace entries of `frame`: its place, at its site or, for an
    /// evaluation frame, at its work in progress, after the locations of
    /// the error an evaluation frame's round returned.
    pub(super) fn entries<'a>(
        &'a self,
        frame: Frame,
        heap: &'a Heap,
    ) -> impl Iterator<Item = Location> + 'a {
        let at_site = move || {
            self.site(frame, heap)
                .map(|site| location(&site.code, site.pc))
        };
        let (raised, place) = match self.view(frame) {
            View::Evaluating(evaluating) => {
                (evaluating.raised(), evaluating.location().or_else(at_site))
            }
            View::Closure(_) | View::Loop(_) | View::Control(_) => (&[][..], at_site()),
        };
        raised.iter().cloned().chain(place)
    }
}

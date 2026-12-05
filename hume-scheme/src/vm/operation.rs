//! Operation frames: how the VM carries out an [`Operation`], a builtin of
//! a provided library that may call a procedure back.
//!
//! An operation starts without a frame, unless a Rust activation is already
//! carrying another one on: then it starts in a frame of its own, which the
//! next step runs, so no operation nests in another's activation. Its slots
//! are the call's arguments, and its pending entries go above those of
//! every operation frame. Each call it makes to a native that runs without
//! the VM runs in place, so an operation whose callees are all such natives
//! completes without a frame. Its first call that needs the VM starts its
//! frame, in the place of the call, then makes that call above it; each
//! round of the frame takes what a call delivered and carries the operation
//! on. When the
//! heap asks for a collection between two answers, the operation starts its
//! frame if it has none and ends the round, so the safe point before the
//! next collects: a value answer waits on the stack, any other in the
//! activation. When the ceiling refuses that frame, the operation goes on
//! without one and the collection waits for its caller's next safe point.
//! Every Scheme value an operation holds lies on the stack, and the
//! activation, the entries and the answers hold none.

use super::room::Place;
use super::stacks::{Activation, Frame, Kind, OperationIndex};
use super::{Site, Vm};
use crate::embedding::Natives;
use crate::error::Error;
use crate::heap::Heap;
use crate::operation::{Answer, Awaits, Machine, Next, Operation};
use crate::value::Value;

/// An operation frame's activation.
pub(super) struct Operating {
    /// The index of the operation's first pending entry.
    pub(super) entries: usize,
    /// How many slots the operation has: its call's arguments.
    slots: usize,
    /// The call the frame took the place of, if any.
    pub(super) site: Option<Site>,
    /// What the frame's next round resumes the operation with.
    resume: Resume,
}

#[cfg(test)]
impl Operating {
    /// The activation of an operation frame without slots whose entries
    /// start at the index `entries` and which awaits a call's value.
    pub(super) fn awaiting_call(entries: usize) -> Self {
        Self {
            entries,
            slots: 0,
            site: None,
            resume: Resume::Call {
                at: 0,
                awaits: Awaits::Count(1),
            },
        }
    }
}

/// What an operation frame's next round resumes the operation with.
#[derive(Clone, Copy)]
enum Resume {
    /// The values the call whose operator was `at` slots past the base
    /// delivered there. The call awaits the count `awaits` says.
    Call { at: usize, awaits: Awaits },
    /// An answer that waited for a collection.
    Answer(Answer),
    /// The operation's start, for one called while another was carried on.
    Start(Operation),
}

/// Where an operation runs: its slots, from `base`, its entries, from
/// `floor`, and its frame.
#[derive(Clone, Copy)]
struct Driving {
    base: usize,
    slots: usize,
    floor: usize,
    frame: Framing,
}

#[derive(Clone, Copy)]
enum Framing {
    /// No frame yet: the call's operator lies below the slots, where
    /// `Place` says the call was made.
    Without(Place),
    /// The running frame, whose kind names this index.
    In(OperationIndex),
}

impl Vm {
    /// Starts `operation`, a call whose `argc` arguments lie on top of the
    /// stack, where `place` says: without a frame, or in a frame the next
    /// step starts it in while another operation is carried on.
    pub(super) fn operate(
        &mut self,
        heap: &mut Heap,
        natives: &mut dyn Natives,
        operation: Operation,
        argc: usize,
        place: Place,
    ) -> Result<(), Error> {
        let mut driving = Driving {
            base: self.stacks.height() - argc,
            slots: argc,
            floor: self.stacks.pending(),
            frame: Framing::Without(place),
        };
        if self.carrying {
            return self.frame(heap, &mut driving, Resume::Start(operation));
        }
        let next = operation.start(&mut self.machine(heap, &driving));
        self.drive(heap, natives, driving, next)
    }

    /// Runs one round of the running frame, the operation frame whose kind
    /// names `index` and whose slot 0 is at `base`: resumes the operation
    /// with what it awaited. A call that delivered a count other than the
    /// one it awaited raises.
    pub(super) fn operation_round(
        &mut self,
        heap: &mut Heap,
        natives: &mut dyn Natives,
        index: OperationIndex,
        base: usize,
    ) -> Result<(), Error> {
        let operating = self.stacks.operating(index);
        let driving = Driving {
            base,
            slots: operating.slots,
            floor: operating.entries,
            frame: Framing::In(index),
        };
        let answer = match operating.resume {
            Resume::Start(operation) => {
                let next = operation.start(&mut self.machine(heap, &driving));
                return self.drive(heap, natives, driving, next);
            }
            Resume::Call { at, awaits } => {
                let count = self.stacks.height() - (base + at);
                if !awaits.admits(count) {
                    return Err(Error::wrong_number_of_values(count));
                }
                Answer::Values(count)
            }
            Resume::Answer(answer) => answer,
        };
        if self.stacks.pending() == driving.floor {
            return self.end_operation(heap, driving, answer);
        }
        let next = self.machine(heap, &driving).resume(answer);
        self.drive(heap, natives, driving, next)
    }

    /// Carries the operation `driving` names on from `next` until it ends,
    /// makes a call that needs the VM, or waits for a collection. An
    /// operation without a frame that raises leaves no entry.
    fn drive(
        &mut self,
        heap: &mut Heap,
        natives: &mut dyn Natives,
        mut driving: Driving,
        next: Result<Next, Error>,
    ) -> Result<(), Error> {
        debug_assert!(
            !self.carrying,
            "an operation is carried on by one activation"
        );
        self.carrying = true;
        let driven = self.carry(heap, natives, &mut driving, next);
        self.carrying = false;
        if driven.is_err()
            && let Framing::Without(_) = driving.frame
        {
            self.stacks.cut_entries(driving.floor);
        }
        driven
    }

    fn carry(
        &mut self,
        heap: &mut Heap,
        natives: &mut dyn Natives,
        driving: &mut Driving,
        mut next: Result<Next, Error>,
    ) -> Result<(), Error> {
        loop {
            let answer = match next? {
                Next::Answer(answer) => answer,
                Next::Call { argc, awaits } => {
                    let operator_at = self.operator_at(argc);
                    // A closure never runs in place, so it skips the
                    // out-of-line test, as `dispatch` does.
                    if matches!(self.stacks[operator_at], Value::Closure(_))
                        || !self.run_function(heap, natives, operator_at, argc)?
                    {
                        let at = operator_at - driving.base;
                        self.frame(heap, driving, Resume::Call { at, awaits })?;
                        return self.call(heap, natives, argc, Place::Above);
                    }
                    if !awaits.admits(1) {
                        return Err(Error::wrong_number_of_values(1));
                    }
                    self.stacks.cut_values(operator_at + 1);
                    Answer::Values(1)
                }
                Next::TailCall { argc } => {
                    return self.operation_tail_call(heap, natives, *driving, argc);
                }
            };
            if self.stacks.pending() == driving.floor {
                return self.end_operation(heap, *driving, answer);
            }
            if self.interrupted() {
                return self.frame(heap, driving, Resume::Answer(answer));
            }
            if heap.needs_collection() && self.frame(heap, driving, Resume::Answer(answer)).is_ok()
            {
                return Ok(());
            }
            next = self.machine(heap, driving).resume(answer);
        }
    }

    /// Makes the operation `driving` names run in its frame, which waits to
    /// be resumed with `resume`: starts the frame where the operation's call
    /// was made if it has none, which the ceiling may refuse.
    #[inline(always)]
    fn frame(&mut self, heap: &Heap, driving: &mut Driving, resume: Resume) -> Result<(), Error> {
        match driving.frame {
            Framing::In(index) => {
                self.stacks.operating(index).resume = resume;
                Ok(())
            }
            Framing::Without(place) => self.open_frame(heap, driving, place, resume),
        }
    }

    /// Starts the frame of the operation `driving` names, which has none,
    /// where `place` says its call was made, as [`Vm::frame`] does.
    #[inline(never)]
    fn open_frame(
        &mut self,
        heap: &Heap,
        driving: &mut Driving,
        place: Place,
        resume: Resume,
    ) -> Result<(), Error> {
        let site = self.site_at(heap, place);
        let start = self.admit(place)?;
        let operating = Operating {
            entries: driving.floor,
            slots: driving.slots,
            site,
            resume,
        };
        self.start(driving.base, Activation::Operation(operating), start);
        let Some(Frame {
            base,
            kind: Kind::Operation(index),
            ..
        }) = self.stacks.top()
        else {
            unreachable!("the operation frame runs");
        };
        driving.base = base;
        driving.frame = Framing::In(index);
        Ok(())
    }

    /// Makes the call whose operator lies below the top `argc` values of the
    /// stack in place of the operation `driving` names: of its frame when it
    /// has one, and else of its own call.
    fn operation_tail_call(
        &mut self,
        heap: &mut Heap,
        natives: &mut dyn Natives,
        driving: Driving,
        argc: usize,
    ) -> Result<(), Error> {
        debug_assert_eq!(
            self.stacks.pending(),
            driving.floor,
            "an operation makes a tail call once its entries are resumed"
        );
        match driving.frame {
            Framing::In(_) => self.call(heap, natives, argc, Place::InPlace),
            Framing::Without(place) => {
                self.stacks.lower(argc + 1, driving.base - 1);
                self.call(heap, natives, argc, place)
            }
        }
    }

    /// Ends the operation `driving` names with its last answer, the values
    /// on top of the stack, which take its call's place and are delivered
    /// as a native's are.
    fn end_operation(
        &mut self,
        heap: &mut Heap,
        driving: Driving,
        answer: Answer,
    ) -> Result<(), Error> {
        let Answer::Values(count) = answer else {
            unreachable!("an operation's result is the values on top of the stack");
        };
        match driving.frame {
            Framing::In(_) => self.finish(heap, count),
            Framing::Without(place) => {
                self.stacks.lower(count, driving.base - 1);
                self.hand_over(heap, count, place)
            }
        }
    }

    /// The machine of the operation `driving` names.
    fn machine<'a>(&'a mut self, heap: &'a mut Heap, driving: &Driving) -> Machine<'a> {
        self.stacks.machine(
            heap,
            driving.base..driving.base + driving.slots,
            driving.floor,
        )
    }
}

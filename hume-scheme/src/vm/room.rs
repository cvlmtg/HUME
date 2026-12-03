//! The ceiling's admission of frames. A frame is built only once the
//! ceiling has admitted it, so a call the ceiling refuses changes nothing:
//! it opens no file and allocates nothing for its frame. An operation's call
//! is the exception: its frame is admitted at its first call that needs the
//! VM, so a refusal comes after the calls it ran in place. Starting a frame
//! the ceiling admitted cannot fail.

use super::control::ControlCall;
use super::stacks::Activation;
use super::{NoRoom, OVERFLOW_HEADROOM, Vm};
use crate::error::Error;

/// Where a frame starts: above the running frame, or in its place.
#[derive(Clone, Copy)]
pub(super) enum Place {
    Above,
    InPlace,
}

/// The ceiling's admission of a frame: where it starts, and the index of
/// the driver whose start lifts the ceiling, if it does. Only
/// [`Vm::admit`] and [`Vm::admit_driver`] make one.
pub(super) struct Start {
    place: Place,
    lift: Option<usize>,
}

impl Vm {
    /// Admits a frame that is no driver where `place` says: in place of the
    /// running frame always, and above it while the ceiling's count of
    /// frames is not active. Raises `recursion limit exceeded` otherwise.
    #[inline(always)]
    pub(super) fn admit(&self, place: Place) -> Result<Start, Error> {
        // The ceiling is never below the limit, so a count under the limit
        // is admitted without working the ceiling out.
        if let Place::Above = place
            && self.stacks.frame_count() >= self.limit
            && self.stacks.frame_count() >= self.ceiling()
        {
            return Err(Error::recursion_limit_exceeded(self.limit));
        }
        Ok(Start { place, lift: None })
    }

    /// Admits a driver frame of `call`, a frame that calls a handler or
    /// an after thunk above frames it does not remove first, where `place`
    /// says. Refuses one that would pass the ceiling, unless it lifts it,
    /// except an exit frame, which starts all the same since the run must
    /// end.
    pub(super) fn admit_driver(&self, place: Place, call: ControlCall) -> Result<Start, NoRoom> {
        if let Some(start) = self.lifting(place) {
            return Ok(start);
        }
        if self.index_at(place) + 2 > self.ceiling() && !matches!(call, ControlCall::Exit(_)) {
            return Err(NoRoom);
        }
        Ok(Start { place, lift: None })
    }

    /// Admits the failing frame, the driver that ends a run for a raise no
    /// handler took, above the running frame, which starts whatever room
    /// is left since the run must end.
    pub(super) fn admit_failing(&self) -> Start {
        let place = Place::Above;
        self.lifting(place).unwrap_or(Start { place, lift: None })
    }

    /// A driver needs its own frame where `place` says and the frame of
    /// the call it makes next. When those would pass the limit and no
    /// driver has lifted the ceiling, the driver lifts it as it starts, so
    /// a raise in the last frames under the limit reaches its handler with
    /// its own object and an escape there calls its afters: the start that
    /// lifts it, `None` when the driver lifts nothing.
    fn lifting(&self, place: Place) -> Option<Start> {
        let index = self.index_at(place);
        let needed = index + 2;
        if self.lifted.is_some() || needed <= self.limit {
            return None;
        }
        debug_assert!(
            needed <= self.limit.saturating_add(OVERFLOW_HEADROOM),
            "under the limit, the headroom has room for a driver"
        );
        Some(Start {
            place,
            lift: Some(index),
        })
    }

    /// Admits a control frame of `call` where `place` says, as a driver
    /// when it is one, raising `recursion limit exceeded` when the ceiling
    /// refuses it.
    pub(super) fn admit_control(&self, place: Place, call: ControlCall) -> Result<Start, Error> {
        if call.drives() {
            return self
                .admit_driver(place, call)
                .map_err(|NoRoom| Error::recursion_limit_exceeded(self.limit));
        }
        self.admit(place)
    }

    /// Starts the frame of `activation` whose slot 0 is at `base` as
    /// `start` admitted it.
    #[inline(always)]
    pub(super) fn start(&mut self, base: usize, activation: Activation, start: Start) {
        if let Some(driver) = start.lift {
            self.lifted = Some(driver);
        }
        #[cfg(test)]
        {
            self.stats.frames_started += 1;
        }
        match start.place {
            Place::Above => self.start_frame(base, activation),
            Place::InPlace => self.stacks.replace_top(base, activation),
        }
    }

    /// The index the frame that `start` admitted takes when it starts.
    pub(super) fn index_of(&self, start: &Start) -> usize {
        self.index_at(start.place)
    }

    /// The index a frame that starts where `place` says takes.
    #[inline(always)]
    fn index_at(&self, place: Place) -> usize {
        match place {
            Place::Above => self.stacks.frame_count(),
            Place::InPlace => self.stacks.frame_count() - 1,
        }
    }
}

//! Selection of the k-th smallest of a run of items, which asks one question
//! at a time.

use super::merge::Step;

/// The size of the groups whose medians choose a pivot.
const GROUP: usize = 5;

/// Four times the number of items beyond three quarters of a range that a
/// partition may keep: a part of `n` items stays whole while `4 * part <= 3 *
/// n + SLACK`. A pivot that is the median of the medians of groups of five
/// leaves at most seven tenths of the items and three more, so only answers
/// that contradict one another keep more.
const SLACK: usize = 12;

/// How many partitions around sampled pivots a range gets to keep at most
/// three quarters of its checkpoint before a guaranteed pivot takes over.
const TRIES: u8 = 3;

/// How a frame chooses its pivot.
#[derive(Clone, Copy)]
enum Choice {
    /// The median of three samples: the first item, the middle one and the
    /// last. `checkpoint` is the size of the range when it last kept at
    /// most three quarters of the one before, and `tries` the partitions
    /// made since.
    Sampled { checkpoint: usize, tries: u8 },
    /// The median of the medians of the groups of five.
    Guaranteed,
}

impl Choice {
    /// Sampled pivots for a range of `len` items, which is a checkpoint.
    fn sampled(len: usize) -> Self {
        Self::Sampled {
            checkpoint: len,
            tries: 0,
        }
    }

    /// The choice for the part of `kept` items a partition made with this
    /// choice keeps of a range of `len` items, or `None` when the part is
    /// sorted by insertion instead.
    fn after(self, len: usize, kept: usize) -> Option<Self> {
        let shrunk = |whole: usize| 4 * kept <= 3 * whole + SLACK;
        match self {
            Self::Guaranteed if !shrunk(len) => None,
            Self::Sampled { checkpoint, .. } if shrunk(checkpoint) => Some(Self::sampled(kept)),
            Self::Sampled { checkpoint, tries } if tries + 1 < TRIES => Some(Self::Sampled {
                checkpoint,
                tries: tries + 1,
            }),
            Self::Sampled { .. } => Some(Self::Guaranteed),
            Self::Guaranteed => Some(Self::sampled(kept)),
        }
    }
}

/// The question of the sort of the three samples that is the next. The
/// samples `a`, `b` and `c` are sorted in their places, so `b` ends as
/// their median.
#[derive(Clone, Copy)]
enum Sample {
    /// Whether `b` precedes `a`.
    First,
    /// Whether `c` precedes `b`.
    Second,
    /// Whether `b`, which held `c`, precedes `a`.
    Third,
}

/// What `Select` is doing in its current frame.
#[derive(Clone, Copy)]
enum Stage {
    /// Sorting the whole range, which has no more than a group of items.
    Small(Insertion),
    /// Sorting the three samples of a sampled pivot.
    Sample(Sample),
    /// Sorting the group `group`, and moving the medians of the groups before
    /// it to the front of the range.
    Medians { group: usize, sorting: Insertion },
    /// Waiting for the selection of the median of the medians, which is the
    /// parent frame's child.
    Pivot,
    /// Partitioning around the pivot at the front of the range: the items
    /// from `lo + 1` before `less_end` precede it, those from `less_end`
    /// before `at` are equivalent to it, those from `greater_start` on
    /// follow it, and those between `at` and `greater_start` are not yet
    /// asked about.
    Partition {
        less_end: usize,
        at: usize,
        greater_start: usize,
        asking: Asking,
    },
}

/// Which of the two questions about the item at `at` is the next.
#[derive(Clone, Copy)]
enum Asking {
    /// Whether the item precedes the pivot.
    Precedes,
    /// Whether the pivot precedes the item.
    Follows,
}

/// A selection of the item of rank `k` in `lo..hi`.
#[derive(Clone, Copy)]
struct Frame {
    lo: usize,
    hi: usize,
    k: usize,
    choice: Choice,
    stage: Stage,
}

impl Frame {
    fn new(lo: usize, hi: usize, k: usize, choice: Choice) -> Self {
        let stage = match choice {
            _ if hi - lo <= GROUP => Stage::Small(Insertion::new(lo, hi)),
            Choice::Sampled { .. } => Stage::Sample(Sample::First),
            Choice::Guaranteed => Stage::Medians {
                group: 0,
                sorting: Insertion::new(lo, lo + GROUP),
            },
        };
        Self {
            lo,
            hi,
            k,
            choice,
            stage,
        }
    }

    /// A selection that sorts the whole range by insertion. It bounds the
    /// work on a range that answers contradicting one another failed to cut
    /// down; answers of one ordering never reach it.
    fn sorting(lo: usize, hi: usize, k: usize) -> Self {
        Self {
            lo,
            hi,
            k,
            choice: Choice::Guaranteed,
            stage: Stage::Small(Insertion::new(lo, hi)),
        }
    }

    /// The places of the three samples.
    fn samples(&self) -> (usize, usize, usize) {
        (self.lo, self.lo + (self.hi - self.lo) / 2, self.hi - 1)
    }

    /// The partition around the pivot at `lo`, before any question.
    fn partition(&self) -> Stage {
        Stage::Partition {
            less_end: self.lo + 1,
            at: self.lo + 1,
            greater_start: self.hi,
            asking: Asking::Precedes,
        }
    }

    /// How many groups the range makes, the last of which may be short.
    fn groups(&self) -> usize {
        (self.hi - self.lo).div_ceil(GROUP)
    }
}

/// A selection of the item of rank `k` of a range of items: a pivot splits
/// the range into the items that precede it, those equivalent to it and
/// those that follow it, and the selection goes on in the part that holds
/// `k`. Each partition asks at most two questions per item.
///
/// A range's pivot is the median of three samples, which takes at most three
/// questions. When [`TRIES`] partitions around such pivots leave more than
/// three quarters of the range they started from, the next pivot is the
/// median of the medians of the groups of five, chosen by a selection over a
/// fifth of the items, whose partition keeps at most seven tenths and three
/// more. So a range shrinks below three quarters within a bounded number of
/// partitions, each asking a number of questions linear in the range, and a
/// selection asks a number linear in the items whatever the ordering does.
///
/// The frames of the recursion are the selection's own: the one being
/// worked on and the parents that wait for the median of medians, a number
/// logarithmic in the items.
///
/// Any sequence of answers ends: each answer advances an index, a partition
/// leaves out at least its pivot, and the selection of a pivot is over a
/// shorter range. The items stay a permutation of what they were. A
/// partition around the median of medians that keeps more than three
/// quarters of its range, which only answers that contradict one another
/// can make, has the rest of the range sorted by insertion instead, so such
/// answers cost a number of questions quadratic in the items, not cubic.
pub(crate) struct Select {
    current: Option<Frame>,
    parents: Vec<Frame>,
}

impl Select {
    /// A selection of the item of rank `k` among the items `lo..hi`, with
    /// `lo <= k < hi`, or of nothing when the range is empty.
    pub(crate) fn new(lo: usize, hi: usize, k: usize) -> Self {
        debug_assert!(hi == lo || (lo <= k && k < hi), "the rank is in the range");
        Self {
            current: Some(Frame::new(lo, hi, k, Choice::sampled(hi - lo))),
            parents: Vec::new(),
        }
    }

    /// Whether the last `run` was `Done`.
    fn is_done(&self) -> bool {
        self.current.is_none()
    }

    /// Takes `answer` to the question the last `run` asked, if it asked
    /// one, and goes on to the next question. When it is `Done`, the item of
    /// rank `k` is at `k`, no item before it follows it, and no item after
    /// it precedes it.
    pub(crate) fn run<T: Copy>(&mut self, items: &mut [T], mut answer: Option<bool>) -> Step {
        while let Some(frame) = &mut self.current {
            match frame.stage {
                Stage::Small(mut sorting) => {
                    let step = sorting.run(items, answer.take());
                    frame.stage = Stage::Small(sorting);
                    if let ask @ Step::Ask { .. } = step {
                        return ask;
                    }
                    self.current = self.parents.pop();
                }
                Stage::Sample(sample) => {
                    let (a, b, c) = frame.samples();
                    let next = match (sample, answer.take()) {
                        (sample, None) => Some(sample),
                        (Sample::First, Some(precedes)) => {
                            if precedes {
                                items.swap(a, b);
                            }
                            Some(Sample::Second)
                        }
                        (Sample::Second, Some(true)) => {
                            items.swap(b, c);
                            Some(Sample::Third)
                        }
                        (Sample::Second, Some(false)) => None,
                        (Sample::Third, Some(precedes)) => {
                            if precedes {
                                items.swap(a, b);
                            }
                            None
                        }
                    };
                    let Some(sample) = next else {
                        items.swap(frame.lo, b);
                        frame.stage = frame.partition();
                        continue;
                    };
                    frame.stage = Stage::Sample(sample);
                    return match sample {
                        Sample::First | Sample::Third => Step::Ask {
                            subject: b,
                            object: a,
                        },
                        Sample::Second => Step::Ask {
                            subject: c,
                            object: b,
                        },
                    };
                }
                Stage::Medians { group, mut sorting } => {
                    let step = sorting.run(items, answer.take());
                    if let ask @ Step::Ask { .. } = step {
                        frame.stage = Stage::Medians { group, sorting };
                        return ask;
                    }
                    let start = frame.lo + group * GROUP;
                    let end = (start + GROUP).min(frame.hi);
                    items.swap(frame.lo + group, start + (end - start - 1) / 2);
                    if end == frame.hi {
                        let medians = frame.groups();
                        let pivot = frame.lo + (medians - 1) / 2;
                        frame.stage = Stage::Pivot;
                        let parent = *frame;
                        self.parents.push(parent);
                        self.current = Some(Frame::new(
                            parent.lo,
                            parent.lo + medians,
                            pivot,
                            Choice::sampled(medians),
                        ));
                    } else {
                        frame.stage = Stage::Medians {
                            group: group + 1,
                            sorting: Insertion::new(end, (end + GROUP).min(frame.hi)),
                        };
                    }
                }
                Stage::Pivot => {
                    let pivot = frame.lo + (frame.groups() - 1) / 2;
                    items.swap(frame.lo, pivot);
                    frame.stage = frame.partition();
                }
                Stage::Partition {
                    mut less_end,
                    mut at,
                    mut greater_start,
                    mut asking,
                } => {
                    match (answer.take(), asking) {
                        (Some(true), Asking::Precedes) => {
                            items.swap(less_end, at);
                            less_end += 1;
                            at += 1;
                        }
                        (Some(false), Asking::Precedes) => asking = Asking::Follows,
                        (Some(true), Asking::Follows) => {
                            greater_start -= 1;
                            items.swap(at, greater_start);
                            asking = Asking::Precedes;
                        }
                        (Some(false), Asking::Follows) => {
                            at += 1;
                            asking = Asking::Precedes;
                        }
                        (None, _) => {}
                    }
                    if at < greater_start {
                        frame.stage = Stage::Partition {
                            less_end,
                            at,
                            greater_start,
                            asking,
                        };
                        return match asking {
                            Asking::Precedes => Step::Ask {
                                subject: at,
                                object: frame.lo,
                            },
                            Asking::Follows => Step::Ask {
                                subject: frame.lo,
                                object: at,
                            },
                        };
                    }
                    items.swap(frame.lo, less_end - 1);
                    let (lo, hi, k, choice) = (frame.lo, frame.hi, frame.k, frame.choice);
                    let kept = if k < less_end - 1 {
                        Some(lo..less_end - 1)
                    } else if k >= greater_start {
                        Some(greater_start..hi)
                    } else {
                        None
                    };
                    self.current = match kept {
                        Some(kept) => Some(match choice.after(hi - lo, kept.len()) {
                            Some(choice) => Frame::new(kept.start, kept.end, k, choice),
                            None => Frame::sorting(kept.start, kept.end, k),
                        }),
                        None => self.parents.pop(),
                    };
                }
            }
        }
        Step::Done
    }
}

/// An insertion sort of a short range of items.
#[derive(Clone, Copy)]
struct Insertion {
    start: usize,
    end: usize,
    /// The item being moved down to its place, and the first one not yet
    /// moved.
    at: usize,
    next: usize,
}

impl Insertion {
    fn new(start: usize, end: usize) -> Self {
        Self {
            start,
            end,
            at: start + 1,
            next: start + 1,
        }
    }

    fn run<T: Copy>(&mut self, items: &mut [T], answer: Option<bool>) -> Step {
        match answer {
            Some(true) => {
                items.swap(self.at, self.at - 1);
                self.at -= 1;
                if self.at == self.start {
                    self.next += 1;
                    self.at = self.next;
                }
            }
            Some(false) => {
                self.next += 1;
                self.at = self.next;
            }
            None => {}
        }
        if self.next >= self.end {
            Step::Done
        } else {
            Step::Ask {
                subject: self.at,
                object: self.at - 1,
            }
        }
    }
}

/// The selection of the middle of a run of `len` items: the item of rank
/// `len / 2`, and for an even `len` also the one of rank `len / 2 - 1`.
pub(crate) struct Median {
    select: Select,
    /// The scan of the items after the lower middle one, which finds the
    /// upper middle one of an even run: each of them is at least the lower.
    upper: Option<Minimum>,
}

/// The scan for the item of `start..end` that no other item of it precedes,
/// which it moves to `start`.
struct Minimum {
    start: usize,
    best: usize,
    next: usize,
    end: usize,
}

impl Minimum {
    fn new(start: usize, end: usize) -> Self {
        Self {
            start,
            best: start,
            next: start + 1,
            end,
        }
    }

    fn run<T: Copy>(&mut self, items: &mut [T], answer: Option<bool>) -> Step {
        if let Some(precedes) = answer {
            if precedes {
                self.best = self.next;
            }
            self.next += 1;
        }
        if self.next >= self.end {
            items.swap(self.start, self.best);
            Step::Done
        } else {
            Step::Ask {
                subject: self.next,
                object: self.best,
            }
        }
    }
}

impl Median {
    pub(crate) fn new(len: usize) -> Self {
        let even = len >= 2 && len.is_multiple_of(2);
        Self {
            select: Select::new(0, len, len / 2 - usize::from(even)),
            upper: even.then(|| Minimum::new(len / 2, len)),
        }
    }

    /// As [`Select::run`]. When it is `Done`, the middle item of an odd
    /// run is at `len / 2`, and the two middle ones of an even run are at
    /// `len / 2 - 1` and `len / 2`.
    pub(crate) fn run<T: Copy>(&mut self, items: &mut [T], mut answer: Option<bool>) -> Step {
        if !self.select.is_done()
            && let ask @ Step::Ask { .. } = self.select.run(items, answer.take())
        {
            return ask;
        }
        match &mut self.upper {
            Some(upper) => upper.run(items, answer),
            None => Step::Done,
        }
    }
}

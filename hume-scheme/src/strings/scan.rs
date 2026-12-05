//! The procedures of SRFI 152 that call a predicate on the characters of a
//! substring, one call per character: `string-every` and `string-any`, the
//! searches `string-index` and `string-skip` with their `-right` twins, the
//! takes and drops by predicate, `string-span`, `string-break`, the trims,
//! and `string-count`, and the walks that call a procedure on each character
//! and keep what it answers: `string-fold`, `string-fold-right`,
//! `string-filter` and `string-remove`.
//!
//! An operation's entry holds a [`Walk`], the indices of the substring and
//! how many characters it has passed, so a predicate that changes the string
//! is read at each index once: the character at the next index is read from
//! the heap when the call is made.

use super::build::{builder, finished, push_builder};
use super::{fresh, optional, string};
use crate::builtin::Builtin;
use crate::chars;
use crate::code::CharClass;
use crate::error::Error;
use crate::heap::StringHandle;
use crate::operation::{Machine, Next, Operation, Pending};
use crate::sequence::{Bounds, range_of};
use crate::strings::operation::{StringOperation, StringPending};
use crate::value::{Value, procedure};
use std::ops::Range;

/// The procedures of `(srfi 152)` that call a procedure on the characters of
/// a substring.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::operation(Operation::String(StringOperation::Check(Check::Every))),
    Builtin::operation(Operation::String(StringOperation::Check(Check::Any))),
    Builtin::operation(Operation::String(StringOperation::Seek(Seek::Locate(
        Direction::Left,
        Stop::OnTrue,
    )))),
    Builtin::operation(Operation::String(StringOperation::Seek(Seek::Locate(
        Direction::Right,
        Stop::OnTrue,
    )))),
    Builtin::operation(Operation::String(StringOperation::Seek(Seek::Locate(
        Direction::Left,
        Stop::OnFalse,
    )))),
    Builtin::operation(Operation::String(StringOperation::Seek(Seek::Locate(
        Direction::Right,
        Stop::OnFalse,
    )))),
    Builtin::operation(Operation::String(StringOperation::Seek(Seek::Cut(
        Cut::TakeWhile,
    )))),
    Builtin::operation(Operation::String(StringOperation::Seek(Seek::Cut(
        Cut::TakeWhileRight,
    )))),
    Builtin::operation(Operation::String(StringOperation::Seek(Seek::Cut(
        Cut::DropWhile,
    )))),
    Builtin::operation(Operation::String(StringOperation::Seek(Seek::Cut(
        Cut::DropWhileRight,
    )))),
    Builtin::operation(Operation::String(StringOperation::Seek(Seek::Cut(
        Cut::Span,
    )))),
    Builtin::operation(Operation::String(StringOperation::Seek(Seek::Cut(
        Cut::Break,
    )))),
    Builtin::operation(Operation::String(StringOperation::Seek(Seek::Cut(
        Cut::Trim,
    )))),
    Builtin::operation(Operation::String(StringOperation::Seek(Seek::Cut(
        Cut::TrimRight,
    )))),
    Builtin::operation(Operation::String(StringOperation::Seek(Seek::Cut(
        Cut::TrimBoth,
    )))),
    Builtin::operation(Operation::String(StringOperation::Count)),
    Builtin::operation(Operation::String(StringOperation::Fold(Direction::Left))),
    Builtin::operation(Operation::String(StringOperation::Fold(Direction::Right))),
    Builtin::operation(Operation::String(StringOperation::Filter(Filter::Keep))),
    Builtin::operation(Operation::String(StringOperation::Filter(Filter::Remove))),
];

/// Which end of a substring a walk starts from.
#[derive(Clone, Copy)]
pub(crate) enum Direction {
    Left,
    Right,
}

/// The answer of a predicate that ends a walk.
#[derive(Clone, Copy)]
pub(crate) enum Stop {
    OnTrue,
    OnFalse,
}

impl Stop {
    fn ends(self, verdict: bool) -> bool {
        matches!(self, Self::OnTrue) == verdict
    }
}

/// A walk over the characters `lo..hi` of a string from one end, which has
/// passed `passed` characters without ending.
#[derive(Clone, Copy)]
pub(crate) struct Walk {
    lo: usize,
    hi: usize,
    passed: usize,
}

impl Walk {
    fn over(range: Range<usize>) -> Self {
        Self {
            lo: range.start,
            hi: range.end,
            passed: 0,
        }
    }

    /// The index of the character the walk asks about next, if it has one
    /// left.
    fn asking(self, direction: Direction) -> Option<usize> {
        (self.passed < self.hi - self.lo).then(|| match direction {
            Direction::Left => self.lo + self.passed,
            Direction::Right => self.hi - 1 - self.passed,
        })
    }

    fn pass(self) -> Self {
        Self {
            passed: self.passed + 1,
            ..self
        }
    }

    /// The index where the passed characters end: the first character the
    /// walk did not pass from the left, one past it from the right.
    fn boundary(self, direction: Direction) -> usize {
        match direction {
            Direction::Left => self.lo + self.passed,
            Direction::Right => self.hi - self.passed,
        }
    }
}

/// Where the string, the procedure and the bounds sit among a call's
/// arguments. Each operation has one layout, held by its `LAYOUT` constant.
#[derive(Clone, Copy)]
enum Layout {
    StringFirst,
    /// The layout of `string-every`, `string-any`, `string-filter` and
    /// `string-remove`.
    PredicateFirst,
    /// The layout of `string-fold` and `string-fold-right`: `(kons knil
    /// string [start end])`.
    Fold,
}

impl Layout {
    const fn string(self) -> usize {
        match self {
            Self::StringFirst => 0,
            Self::PredicateFirst => 1,
            Self::Fold => 2,
        }
    }

    /// The slot of `start`, which `end` follows.
    const fn bounds(self) -> usize {
        match self {
            Self::StringFirst | Self::PredicateFirst => 2,
            Self::Fold => 3,
        }
    }

    const fn procedure(self) -> usize {
        match self {
            Self::StringFirst => 1,
            Self::PredicateFirst | Self::Fold => 0,
        }
    }
}

/// The walk over the substring a call names, after its predicate is
/// checked. The start and end follow the first two arguments.
fn begin(machine: &Machine<'_>, layout: Layout) -> Result<Walk, Error> {
    if let Some(&predicate) = machine.slots().get(layout.procedure()) {
        procedure(predicate)?;
    }
    let bounds = Bounds::trailing(optional(machine.slots(), layout.bounds()));
    let (_, range) = range_of::<StringHandle>(machine.heap, machine.slot(layout.string()), bounds)?;
    Ok(Walk::over(range))
}

/// The character at `index` of the call's string, as the heap holds it now.
#[inline(always)]
fn character_at(machine: &Machine<'_>, layout: Layout, index: usize) -> Result<char, Error> {
    let handle = string(machine.slot(layout.string()))?;
    Ok(machine.heap.string(handle).char_at(index))
}

/// Calls the predicate of the call on the character at `index`.
fn ask(
    machine: &mut Machine<'_>,
    layout: Layout,
    index: usize,
    entry: StringPending,
) -> Result<Next, Error> {
    let character = character_at(machine, layout, index)?;
    Ok(call_with(machine, layout, entry, &[Value::Char(character)]))
}

/// Calls the procedure of the call on `arguments`, awaiting one value for
/// `entry`.
#[inline(always)]
fn call_with(
    machine: &mut Machine<'_>,
    layout: Layout,
    entry: StringPending,
    arguments: &[Value],
) -> Next {
    let procedure = machine.slot(layout.procedure());
    machine.push_entry(Pending::String(entry));
    machine.call(procedure, arguments)
}

/// `string-every` or `string-any`.
#[derive(Clone, Copy)]
pub(crate) enum Check {
    /// The last answer, or `#f` at the first false one.
    Every,
    /// The first true answer.
    Any,
}

impl Check {
    const LAYOUT: Layout = Layout::PredicateFirst;

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Every => "string-every",
            Self::Any => "string-any",
        }
    }
}

pub(super) fn start_check(machine: &mut Machine<'_>, check: Check) -> Result<Next, Error> {
    let walk = begin(machine, Check::LAYOUT)?;
    check_from(machine, check, walk)
}

/// Calls the predicate on the next character, or answers when none is left.
fn check_from(machine: &mut Machine<'_>, check: Check, walk: Walk) -> Result<Next, Error> {
    match walk.asking(Direction::Left) {
        Some(index) => ask(
            machine,
            Check::LAYOUT,
            index,
            StringPending::Checking(check, walk),
        ),
        None => Ok(machine.give(Value::Bool(matches!(check, Check::Every)))),
    }
}

pub(super) fn checked(machine: &mut Machine<'_>, check: Check, walk: Walk) -> Result<Next, Error> {
    let answer = machine.pop();
    match check {
        Check::Every if !answer.is_true() => return Ok(machine.give(Value::Bool(false))),
        Check::Any if answer.is_true() => return Ok(machine.give(answer)),
        Check::Every | Check::Any => {}
    }
    let walk = walk.pass();
    if matches!(check, Check::Every) && walk.asking(Direction::Left).is_none() {
        return Ok(machine.give(answer));
    }
    check_from(machine, check, walk)
}

/// The layout of `string-count`.
const COUNT_LAYOUT: Layout = Layout::StringFirst;

/// `string-count`.
pub(super) fn start_count(machine: &mut Machine<'_>) -> Result<Next, Error> {
    let walk = begin(machine, COUNT_LAYOUT)?;
    count_from(machine, walk, 0)
}

fn count_from(machine: &mut Machine<'_>, walk: Walk, counted: usize) -> Result<Next, Error> {
    match walk.asking(Direction::Left) {
        Some(index) => ask(
            machine,
            COUNT_LAYOUT,
            index,
            StringPending::Counting(walk, counted),
        ),
        None => Ok(machine.give(Value::count(counted))),
    }
}

pub(super) fn counted(
    machine: &mut Machine<'_>,
    walk: Walk,
    counted: usize,
) -> Result<Next, Error> {
    let verdict = machine.pop().is_true();
    count_from(machine, walk.pass(), counted + usize::from(verdict))
}

/// The procedures that walk from one end until the predicate gives an
/// answer.
#[derive(Clone, Copy)]
pub(crate) enum Seek {
    /// `string-index`, `string-index-right`, `string-skip`,
    /// `string-skip-right`: the index of the character that ends the walk.
    Locate(Direction, Stop),
    /// A procedure that answers with what the walk passed, or what it did
    /// not.
    Cut(Cut),
}

/// What a [`Seek::Cut`] answers with, from the index where its walk ends.
#[derive(Clone, Copy)]
pub(crate) enum Cut {
    /// `string-take-while`: the prefix the walk passes.
    TakeWhile,
    /// `string-take-while-right`: the suffix it passes.
    TakeWhileRight,
    /// `string-drop-while`: what is left after that prefix.
    DropWhile,
    /// `string-drop-while-right`: what is left before that suffix.
    DropWhileRight,
    /// `string-span`: the prefix and what is left, as two values.
    Span,
    /// `string-break`: `string-span` of the negated predicate.
    Break,
    /// `string-trim`, which takes its predicate after the string and
    /// defaults it to `char-whitespace?`.
    Trim,
    /// `string-trim-right`.
    TrimRight,
    /// `string-trim-both`: a `Trim` walk, then a `TrimRight` walk of what
    /// it left.
    TrimBoth,
}

impl Seek {
    const LAYOUT: Layout = Layout::StringFirst;

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Locate(Direction::Left, Stop::OnTrue) => "string-index",
            Self::Locate(Direction::Right, Stop::OnTrue) => "string-index-right",
            Self::Locate(Direction::Left, Stop::OnFalse) => "string-skip",
            Self::Locate(Direction::Right, Stop::OnFalse) => "string-skip-right",
            Self::Cut(Cut::TakeWhile) => "string-take-while",
            Self::Cut(Cut::TakeWhileRight) => "string-take-while-right",
            Self::Cut(Cut::DropWhile) => "string-drop-while",
            Self::Cut(Cut::DropWhileRight) => "string-drop-while-right",
            Self::Cut(Cut::Span) => "string-span",
            Self::Cut(Cut::Break) => "string-break",
            Self::Cut(Cut::Trim) => "string-trim",
            Self::Cut(Cut::TrimRight) => "string-trim-right",
            Self::Cut(Cut::TrimBoth) => "string-trim-both",
        }
    }

    /// Whether the call may leave its predicate out.
    pub(crate) const fn trims(self) -> bool {
        matches!(self, Self::Cut(Cut::Trim | Cut::TrimRight | Cut::TrimBoth))
    }

    const fn direction(self) -> Direction {
        match self {
            Self::Locate(direction, _) => direction,
            Self::Cut(Cut::TakeWhileRight | Cut::DropWhileRight | Cut::TrimRight) => {
                Direction::Right
            }
            Self::Cut(_) => Direction::Left,
        }
    }

    const fn stop(self) -> Stop {
        match self {
            Self::Locate(_, stop) => stop,
            Self::Cut(Cut::Break) => Stop::OnTrue,
            Self::Cut(_) => Stop::OnFalse,
        }
    }
}

pub(super) fn start_seek(machine: &mut Machine<'_>, seek: Seek) -> Result<Next, Error> {
    let walk = begin(machine, Seek::LAYOUT)?;
    seek_from(machine, seek, walk)
}

/// Asks the predicate about the next character, or ends the walk when it
/// has none. A trim without a predicate asks `char-whitespace?` in place.
fn seek_from(machine: &mut Machine<'_>, seek: Seek, mut walk: Walk) -> Result<Next, Error> {
    let has_predicate = machine.slots().len() > 1;
    while let Some(index) = walk.asking(seek.direction()) {
        if has_predicate {
            return ask(
                machine,
                Seek::LAYOUT,
                index,
                StringPending::Seeking(seek, walk),
            );
        }
        let character = character_at(machine, Seek::LAYOUT, index)?;
        let verdict = chars::is(CharClass::Whitespace, Value::Char(character))?.is_true();
        if seek.stop().ends(verdict) {
            return stopped(machine, seek, walk);
        }
        walk = walk.pass();
    }
    ended(machine, seek, walk)
}

pub(super) fn sought(machine: &mut Machine<'_>, seek: Seek, walk: Walk) -> Result<Next, Error> {
    let verdict = machine.pop().is_true();
    if seek.stop().ends(verdict) {
        return stopped(machine, seek, walk);
    }
    seek_from(machine, seek, walk.pass())
}

/// The walk ended on the character it asked about.
fn stopped(machine: &mut Machine<'_>, seek: Seek, walk: Walk) -> Result<Next, Error> {
    match seek {
        Seek::Locate(direction, _) => {
            let index = walk
                .asking(direction)
                .expect("a walk stops on a character it asked about");
            Ok(machine.give(Value::count(index)))
        }
        Seek::Cut(cut) => cut_at(machine, cut, walk),
    }
}

/// The walk passed every character without ending.
fn ended(machine: &mut Machine<'_>, seek: Seek, walk: Walk) -> Result<Next, Error> {
    match seek {
        Seek::Locate(..) => Ok(machine.give(Value::Bool(false))),
        Seek::Cut(cut) => cut_at(machine, cut, walk),
    }
}

/// Answers a cut of the substring `walk` ranges over at the index its walk
/// ended at.
fn cut_at(machine: &mut Machine<'_>, cut: Cut, walk: Walk) -> Result<Next, Error> {
    let at = walk.boundary(Seek::Cut(cut).direction());
    let handle = string(machine.slot(0))?;
    let (lo, hi) = (walk.lo, walk.hi);
    let heap = &mut *machine.heap;
    let value = match cut {
        Cut::TakeWhile => fresh(heap, handle, lo..at)?,
        Cut::TakeWhileRight | Cut::DropWhile | Cut::Trim => fresh(heap, handle, at..hi)?,
        Cut::DropWhileRight | Cut::TrimRight => fresh(heap, handle, lo..at)?,
        Cut::Span | Cut::Break => {
            let head = fresh(heap, handle, lo..at)?;
            let tail = fresh(heap, handle, at..hi)?;
            return Ok(machine.give_values(&[head, tail]));
        }
        Cut::TrimBoth => {
            let rest = Walk::over(at..hi);
            return seek_from(machine, Seek::Cut(Cut::TrimRight), rest);
        }
    };
    Ok(machine.give(value))
}

/// `string-fold` and `string-fold-right`: `kons` is called on each character
/// and the accumulator the last call returned, which lives in slot 1.
pub(super) fn start_fold(machine: &mut Machine<'_>, direction: Direction) -> Result<Next, Error> {
    let walk = begin(machine, FOLD_LAYOUT)?;
    fold_from(machine, direction, walk)
}

const FOLD_LAYOUT: Layout = Layout::Fold;
const ACCUMULATOR: usize = 1;

fn fold_from(machine: &mut Machine<'_>, direction: Direction, walk: Walk) -> Result<Next, Error> {
    let Some(index) = walk.asking(direction) else {
        let accumulator = machine.slot(ACCUMULATOR);
        return Ok(machine.give(accumulator));
    };
    let character = character_at(machine, FOLD_LAYOUT, index)?;
    let accumulator = machine.slot(ACCUMULATOR);
    Ok(call_with(
        machine,
        FOLD_LAYOUT,
        StringPending::Folding(direction, walk),
        &[Value::Char(character), accumulator],
    ))
}

pub(super) fn folded(
    machine: &mut Machine<'_>,
    direction: Direction,
    walk: Walk,
) -> Result<Next, Error> {
    let accumulator = machine.pop();
    machine.set_slot(ACCUMULATOR, accumulator);
    fold_from(machine, direction, walk.pass())
}

/// `string-filter` or `string-remove`.
#[derive(Clone, Copy)]
pub(crate) enum Filter {
    /// Keeps the characters the predicate accepts.
    Keep,
    /// Keeps the characters it refuses.
    Remove,
}

impl Filter {
    const LAYOUT: Layout = Layout::PredicateFirst;

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Keep => "string-filter",
            Self::Remove => "string-remove",
        }
    }

    const fn keeps(self, verdict: bool) -> bool {
        matches!(self, Self::Keep) == verdict
    }
}

pub(super) fn start_filter(machine: &mut Machine<'_>, filter: Filter) -> Result<Next, Error> {
    let walk = begin(machine, Filter::LAYOUT)?;
    push_builder(machine);
    filter_from(machine, filter, walk)
}

/// Asks the predicate about the next character, which the entry keeps for
/// the answer, or answers with the characters kept when none is left.
fn filter_from(machine: &mut Machine<'_>, filter: Filter, walk: Walk) -> Result<Next, Error> {
    let Some(index) = walk.asking(Direction::Left) else {
        return finished(machine);
    };
    let character = character_at(machine, Filter::LAYOUT, index)?;
    Ok(call_with(
        machine,
        Filter::LAYOUT,
        StringPending::Filtering(filter, walk, character),
        &[Value::Char(character)],
    ))
}

pub(super) fn filtered(
    machine: &mut Machine<'_>,
    filter: Filter,
    walk: Walk,
    character: char,
) -> Result<Next, Error> {
    if filter.keeps(machine.pop().is_true()) {
        let to = builder(machine)?;
        machine.heap.string_push(to, character);
    }
    filter_from(machine, filter, walk.pass())
}

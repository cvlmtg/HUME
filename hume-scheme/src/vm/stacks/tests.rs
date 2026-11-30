use super::*;
use crate::code::{ListLoop, Loop};
use crate::heap::ClosureHandle;
use crate::lists::Builder;
use crate::testing::{as_fixnum, compile_form, top_level};
use crate::vm::{Kept, Looping, Running};

/// A closure to run frames of.
fn closure() -> ClosureHandle {
    let (mut heap, mut top) = top_level();
    compile_form("0", &mut heap, &mut top)
}

fn closure_frame(closure: ClosureHandle, cells: usize) -> Activation {
    Activation::Closure(Running { pc: 0, closure }, cells)
}

fn loop_frame() -> Activation {
    Activation::Protocol(Protocol::Loop(Looping {
        kind: Loop::List(ListLoop::Map),
        argc: 1,
        site: None,
        kept: Kept::List(Builder::default()),
    }))
}

/// Stacks holding the fixnums `values`.
fn holding(values: &[i64]) -> Stacks {
    let mut stacks = Stacks::default();
    stacks.extend(values.iter().map(|&n| Value::Fixnum(n)));
    stacks
}

fn fixnums(stacks: &Stacks) -> Vec<i64> {
    stacks
        .values()
        .iter()
        .map(|&value| as_fixnum(value))
        .collect()
}

#[test]
fn ending_a_frame_leaves_its_value_at_its_operators_index() {
    let closure = closure();
    let mut stacks = holding(&[10, 11, 12]);
    stacks.push_frame(2, closure_frame(closure, 2));
    stacks.extend([Value::Fixnum(13)]);
    stacks.end_with(Value::Fixnum(20));
    assert_eq!(fixnums(&stacks), [10, 20]);
    assert_eq!((stacks.frame_count(), stacks.cells().len()), (0, 0));

    let mut stacks = holding(&[10, 11, 12]);
    stacks.push_frame(2, closure_frame(closure, 1));
    stacks.extend([13, 14, 15].map(Value::Fixnum));
    stacks.end_keeping(2);
    assert_eq!(fixnums(&stacks), [10, 14, 15]);
    assert_eq!((stacks.frame_count(), stacks.cells().len()), (0, 0));
}

#[test]
fn a_frame_in_place_of_the_running_one_moves_down_onto_its_slots() {
    let closure = closure();
    let mut stacks = holding(&[10, 11, 12]);
    stacks.push_frame(1, closure_frame(closure, 3));
    // The new frame's operator is at 3 and its slot 0 at 4.
    stacks.extend([13, 14].map(Value::Fixnum));
    stacks.replace_top(4, loop_frame());
    assert_eq!(fixnums(&stacks), [13, 14]);
    let frame = stacks.top().expect("the new frame runs");
    assert_eq!(frame.base, 1);
    assert!(matches!(stacks.view(frame), View::Loop(_)));
    assert_eq!((stacks.frame_count(), stacks.cells().len()), (1, 0));
}

#[test]
fn a_cut_drops_the_frames_above_with_their_values_cells_and_activations() {
    let closure = closure();
    let mut stacks = holding(&[10, 11]);
    stacks.push_frame(1, closure_frame(closure, 1));
    stacks.extend([12, 13].map(Value::Fixnum));
    stacks.push_frame(3, closure_frame(closure, 2));
    stacks.extend([14, 15].map(Value::Fixnum));
    stacks.push_frame(5, loop_frame());
    stacks.extend([16, 17].map(Value::Fixnum));
    stacks.cut_keeping(1, 5..7);
    assert_eq!(fixnums(&stacks), [10, 11, 15, 16]);
    assert_eq!(stacks.frame_count(), 1);
    assert_eq!(stacks.cells().len(), 1);
    assert!(stacks.protocols.is_empty());

    stacks.push_frame(3, closure_frame(closure, 1));
    stacks.cut_keeping(1, 4..4);
    assert_eq!(fixnums(&stacks), [10, 11]);
    assert_eq!((stacks.frame_count(), stacks.cells().len()), (1, 1));

    stacks.clear();
    assert!(stacks.is_empty());
}

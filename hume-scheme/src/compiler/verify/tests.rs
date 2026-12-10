use super::*;
use crate::code::{
    CaptureIndex, CaptureSource, CellIndex, Clause, CodeIndex, ConstantIndex, FormalsShape, Takes,
};

const R0: Reg = Reg::new(0);
const R1: Reg = Reg::new(1);

/// A one-clause code of no parameters.
fn code(
    instructions: Vec<Instr>,
    registers: u32,
    cells: u32,
    captures: Vec<CaptureSource>,
) -> Code {
    Code {
        clauses: Clauses::Lambda(Clause {
            shape: FormalsShape::NONE,
            entry: 0,
            cells,
        }),
        captures: captures.into_iter().map(Some).collect(),
        name: None,
        instructions,
        registers,
        spans: Vec::new(),
    }
}

/// A code that makes a closure of code 1 into `R0` and returns it, with
/// `registers` registers and `cells` cells, the second instruction writing
/// `R1` when `writes_r1`.
fn maker(registers: u32, cells: u32, writes_r1: bool) -> Code {
    let mut instructions = Vec::new();
    if writes_r1 {
        instructions.push(Instr::Unspecified { dst: R1 });
    }
    instructions.extend([
        Instr::MakeClosure {
            dst: R0,
            code: CodeIndex::new(1),
        },
        Instr::Return { src: R0 },
    ]);
    code(instructions, registers, cells, Vec::new())
}

/// A code whose closure captures what `captures` names, and returns its
/// first capture.
fn made(captures: Vec<CaptureSource>) -> Code {
    code(
        vec![
            Instr::Capture {
                dst: R0,
                capture: CaptureIndex::new(0),
            },
            Instr::Return { src: R0 },
        ],
        1,
        0,
        captures,
    )
}

#[test]
fn a_well_formed_unit_passes() {
    let codes = [maker(2, 1, true), made(vec![CaptureSource::Local(R1)])];
    assert_eq!(verify(&codes, 0, &[]), Ok(()));
    let codes = [code(
        vec![
            Instr::Constant {
                dst: R0,
                constant: ConstantIndex::new(0),
            },
            Instr::Return { src: R0 },
        ],
        1,
        0,
        Vec::new(),
    )];
    assert_eq!(verify(&codes, 1, &[]), Ok(()));
}

#[test]
fn every_index_an_instruction_names_is_in_range() {
    let returns_r0 = Instr::Return { src: R0 };
    let constant_r0 = Instr::Constant {
        dst: R0,
        constant: ConstantIndex::new(0),
    };
    let cases: [(&str, Vec<Code>, usize, &str); 9] = [
        (
            "a write past the frame",
            vec![code(
                vec![
                    Instr::Constant {
                        dst: R1,
                        constant: ConstantIndex::new(0),
                    },
                    constant_r0,
                    returns_r0,
                ],
                1,
                0,
                Vec::new(),
            )],
            1,
            "past the frame",
        ),
        (
            "a receive's variable past the frame",
            vec![code(
                vec![
                    constant_r0,
                    Instr::Receive {
                        base: R0,
                        required: 2,
                        rest: false,
                        formals: ConstantIndex::new(0),
                    },
                    returns_r0,
                ],
                1,
                0,
                Vec::new(),
            )],
            1,
            "past the frame",
        ),
        (
            "a cell past the clause's",
            vec![code(
                vec![
                    constant_r0,
                    Instr::SetCell {
                        cell: CellIndex::new(0),
                        src: R0,
                    },
                    returns_r0,
                ],
                1,
                0,
                Vec::new(),
            )],
            1,
            "past its clause's cells",
        ),
        (
            "a capture past the code's",
            vec![made(Vec::new())],
            0,
            "past the code's captures",
        ),
        (
            "a constant past the unit's",
            vec![code(vec![constant_r0, returns_r0], 1, 0, Vec::new())],
            0,
            "past the unit's constants",
        ),
        (
            "a closure of a code past the unit's",
            vec![maker(1, 0, false)],
            0,
            "past the unit's codes",
        ),
        (
            "a closure capturing a register never written",
            vec![maker(2, 0, false), made(vec![CaptureSource::Local(R1)])],
            0,
            "before it is written",
        ),
        (
            "a closure capturing a cell past the clause's",
            vec![
                maker(1, 0, false),
                made(vec![CaptureSource::Cell(CellIndex::new(0))]),
            ],
            0,
            "past its clause's cells",
        ),
        (
            "a closure capturing a capture past the code's",
            vec![
                maker(1, 0, false),
                made(vec![CaptureSource::Capture(CaptureIndex::new(0))]),
            ],
            0,
            "past the code's captures",
        ),
    ];
    for (case, codes, constants, problem) in cases {
        match verify(&codes, constants, &[]) {
            Err(found) => assert!(found.contains(problem), "{case}: {found}"),
            Ok(()) => panic!("{case} passes"),
        }
    }
}

#[test]
fn a_jump_back_brings_its_head_what_the_head_reads() {
    let r2 = Reg::new(2);
    let constant = |dst| Instr::Constant {
        dst,
        constant: ConstantIndex::new(0),
    };
    let loop_through = |body: Instr| {
        code(
            vec![
                constant(R0),
                constant(R1),
                constant(r2),
                Instr::JumpIfFalse { src: R0, target: 6 },
                body,
                Instr::JumpBack { target: 3 },
                Instr::Return { src: r2 },
            ],
            3,
            0,
            Vec::new(),
        )
    };
    let moving = loop_through(Instr::Move { dst: R1, src: R0 });
    assert_eq!(verify(&[moving], 1, &[]), Ok(()));
    // The call leaves the registers past its base unwritten, so `r2` is
    // not written on every path that reaches the return.
    let calling = loop_through(Instr::Call {
        base: R1,
        argc: 0,
        takes: Takes::One,
    });
    let found = verify(&[calling], 1, &[]).expect_err("the return reads a dropped register");
    assert!(found.contains("before it is written"), "{found}");
    let unreached = code(
        vec![
            Instr::Jump { target: 2 },
            Instr::Return { src: R0 },
            constant(R0),
            Instr::JumpBack { target: 1 },
        ],
        1,
        0,
        Vec::new(),
    );
    let found = verify(&[unreached], 1, &[]).expect_err("the jump back lands where no path went");
    assert!(found.contains("no path reached"), "{found}");
}

#[test]
fn a_test_that_jumps_back_brings_its_target_what_the_target_reads() {
    let r2 = Reg::new(2);
    let constant = |dst| Instr::Constant {
        dst,
        constant: ConstantIndex::new(0),
    };
    // The loop's test at 3 jumps to its body at 5, and the body ends with
    // the test again, which jumps back to 5 or goes on to the exit at 4.
    let loop_through = |body: Instr| {
        code(
            vec![
                constant(R0),
                constant(R1),
                constant(r2),
                Instr::JumpIfFalse { src: R0, target: 5 },
                Instr::Return { src: r2 },
                body,
                Instr::JumpIfFalseBack { src: R0, target: 5 },
                Instr::JumpBack { target: 4 },
            ],
            3,
            0,
            Vec::new(),
        )
    };
    let moving = loop_through(Instr::Move { dst: R1, src: R0 });
    assert_eq!(verify(&[moving], 1, &[]), Ok(()));
    // The call leaves the registers past its base unwritten, so `r2` is
    // not written on the path that jumps back to the return.
    let calling = loop_through(Instr::Call {
        base: R1,
        argc: 0,
        takes: Takes::One,
    });
    let found = verify(&[calling], 1, &[]).expect_err("the return reads a dropped register");
    assert!(found.contains("before it is written"), "{found}");
    let unreached = code(
        vec![
            Instr::Jump { target: 2 },
            Instr::Return { src: R0 },
            constant(R0),
            Instr::JumpIfFalseBack { src: R0, target: 1 },
            Instr::Return { src: R0 },
        ],
        1,
        0,
        Vec::new(),
    );
    let found = verify(&[unreached], 1, &[]).expect_err("the test jumps back where no path went");
    assert!(found.contains("no path reached"), "{found}");
}

/// A code that calls `R0` for the values a receive takes, naming the
/// receive at `receive`, with `between` after the call.
fn call_for_values(receive: u32, between: Option<Instr>) -> Code {
    let mut instructions = vec![
        Instr::Unspecified { dst: R0 },
        Instr::CallForValues {
            base: R0,
            argc: 0,
            receive,
        },
    ];
    instructions.extend(between);
    instructions.extend([
        Instr::Receive {
            base: R0,
            required: 0,
            rest: false,
            formals: ConstantIndex::new(0),
        },
        Instr::Return { src: R0 },
    ]);
    code(instructions, 2, 0, Vec::new())
}

#[test]
fn a_call_for_values_reaches_the_receive_it_names() {
    assert_eq!(verify(&[call_for_values(2, None)], 1, &[]), Ok(()));
    let found = verify(&[call_for_values(3, None)], 1, &[]).expect_err("the receive is at 2");
    assert!(
        found.contains("names the receive at 3, and reaches 2"),
        "{found}"
    );
    let between = Some(Instr::Unspecified { dst: R1 });
    let found = verify(&[call_for_values(3, between)], 1, &[]).expect_err("R1 is written between");
    assert!(
        found.contains("the values of a call for a receive reach"),
        "{found}"
    );
}

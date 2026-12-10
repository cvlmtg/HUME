//! A check of what the VM relies on in a code the compiler emits, run on
//! every code the tests compile: each jump lands ahead of it or back where
//! a path already reached, as a loop's jumps back do; no path runs off the
//! end of a clause; every register, cell, capture, code and
//! constant an instruction names is in range; every register an
//! instruction reads, a closure's captures included, was written on every
//! path that reaches it, where a call leaves its base register written and
//! those past it not; and the code after every call for a `Receive`
//! reaches the one it names, past jumps and the move of a single value.

#[cfg(test)]
mod tests;

use rustc_hash::{FxHashMap, FxHashSet};

use super::index;
use crate::code::{
    CaptureIndex, CaptureSource, CellIndex, Clauses, Code, ConstantIndex, DirectCall, Instr, Reg,
};

/// The registers written on a path, one bit each, up to the highest
/// written one's word.
#[derive(Clone, Default)]
struct Written(Vec<u64>);

impl Written {
    fn contains(&self, register: Reg) -> bool {
        let index = register.index();
        self.0
            .get(index / 64)
            .is_some_and(|word| word & (1 << (index % 64)) != 0)
    }

    fn insert(&mut self, register: Reg) {
        let index = register.index();
        if self.0.len() <= index / 64 {
            self.0.resize(index / 64 + 1, 0);
        }
        self.0[index / 64] |= 1 << (index % 64);
    }

    /// Keeps the registers up to `last`, included, and drops the others.
    fn keep_through(&mut self, last: Reg) {
        let index = last.index() + 1;
        self.0.truncate(index.div_ceil(64));
        if let Some(word) = self.0.get_mut(index / 64)
            && !index.is_multiple_of(64)
        {
            *word &= (1 << (index % 64)) - 1;
        }
    }

    /// Whether every register `other` holds is written here too.
    fn contains_all(&self, other: &Self) -> bool {
        other
            .0
            .iter()
            .enumerate()
            .all(|(index, &word)| word & !self.0.get(index).copied().unwrap_or(0) == 0)
    }

    fn intersect(&mut self, other: &Self) {
        self.0.truncate(other.0.len());
        for (bits, other) in self.0.iter_mut().zip(&other.0) {
            *bits &= other;
        }
    }
}

/// Checks every code of a unit of `codes` and `constants` constants.
pub(super) fn verify(
    codes: &[Code],
    constants: usize,
    directs: &[DirectCall],
) -> Result<(), String> {
    codes.iter().enumerate().try_for_each(|(index, code)| {
        verify_code(codes, code, constants, directs)
            .map_err(|problem| format!("code {index}: {problem}"))
    })
}

fn verify_code(
    codes: &[Code],
    code: &Code,
    constants: usize,
    directs: &[DirectCall],
) -> Result<(), String> {
    let mut back = FxHashMap::default();
    while pass(codes, code, constants, directs, &mut back)? {}
    Ok(())
}

/// One pass over `code`, in which each pc a jump lands back at starts from
/// what `back` holds for it. Returns whether a jump back brought fewer
/// registers to its target than `back` held, which it then holds.
fn pass(
    codes: &[Code],
    code: &Code,
    constants: usize,
    directs: &[DirectCall],
    back: &mut FxHashMap<usize, Written>,
) -> Result<bool, String> {
    let instructions = &code.instructions;
    // Only a pc a jump lands back at keeps the registers written where it
    // is reached: a set per pc would take the code's instructions times its
    // registers.
    let heads: FxHashSet<usize> = instructions
        .iter()
        .enumerate()
        .filter_map(|(pc, instr)| {
            let target = instr.target()? as usize;
            (target <= pc).then_some(target)
        })
        .collect();
    let mut reached: FxHashMap<usize, Written> = FxHashMap::default();
    let mut narrowed = false;
    let mut entries = match &code.clauses {
        Clauses::Lambda(clause) => vec![*clause],
        Clauses::CaseLambda(clauses) => clauses.clone(),
        Clauses::Extended(extended) => vec![extended.clause],
    };
    entries.sort_unstable_by_key(|clause| clause.entry);
    let mut pending: FxHashMap<usize, Written> = FxHashMap::default();
    let mut ends = Vec::new();
    for clause in &entries {
        let parameters = clause.shape.required + usize::from(clause.shape.rest);
        let mut written = Written::default();
        for register in 0..parameters {
            written.insert(Reg::new(index(register)));
        }
        pending.insert(clause.entry as usize, written);
        ends.push(clause.entry as usize);
    }
    ends.push(instructions.len());
    let mut current: Option<Written> = None;
    let mut clause_cells = 0;
    let mut next_clause = entries.iter().peekable();
    for (pc, &instr) in instructions.iter().enumerate() {
        while let Some(clause) = next_clause.next_if(|clause| clause.entry as usize <= pc) {
            clause_cells = clause.cells;
        }
        if let Some(arrived) = pending.remove(&pc) {
            match &mut current {
                Some(written) => written.intersect(&arrived),
                None => current = Some(arrived),
            }
        }
        let Some(mut written) = current.take() else {
            continue;
        };
        if let Some(arrived) = back.get(&pc) {
            written.intersect(arrived);
        }
        if heads.contains(&pc) {
            reached.insert(pc, written.clone());
        }
        let in_frame = |register: Reg| {
            if register.index() < code.registers as usize {
                Ok(())
            } else {
                Err(format!("{instr:?} at {pc} names a register past the frame"))
            }
        };
        let read = |written: &Written, register: Reg| {
            in_frame(register)?;
            if written.contains(register) {
                Ok(())
            } else {
                Err(format!(
                    "{instr:?} at {pc} reads {register:?} before it is written"
                ))
            }
        };
        let write = |written: &mut Written, register: Reg| {
            in_frame(register)?;
            written.insert(register);
            Ok::<(), String>(())
        };
        // Carries the registers written at a jump at `pc` to its target:
        // ahead, where the paths that reach it meet, and back, where a path
        // already reached, which the next pass starts from what both wrote.
        let mut jump = |written: &Written, pc: usize, target: u32| {
            let target = target as usize;
            if target > pc {
                match pending.get_mut(&target) {
                    Some(arrived) => arrived.intersect(written),
                    None => {
                        pending.insert(target, written.clone());
                    }
                }
                return Ok(());
            }
            let head = reached.get(&target).ok_or_else(|| {
                format!("the jump at {pc} lands back at {target}, which no path reached")
            })?;
            if !written.contains_all(head) {
                back.entry(target)
                    .or_insert_with(|| written.clone())
                    .intersect(written);
                narrowed = true;
            }
            Ok::<(), String>(())
        };
        let within = |index: usize, len: usize, past: &str| {
            if index < len {
                Ok(())
            } else {
                Err(format!("{instr:?} at {pc} names {past}"))
            }
        };
        let cell = |cell: CellIndex| {
            within(
                cell.index(),
                clause_cells as usize,
                "a cell past its clause's cells",
            )
        };
        let capture = |capture: CaptureIndex| {
            within(
                capture.index(),
                code.captures.len(),
                "a capture past the code's captures",
            )
        };
        let constant = |constant: ConstantIndex| {
            within(
                constant.index(),
                constants,
                "a constant past the unit's constants",
            )
        };
        let mut ends_path = false;
        match instr {
            Instr::Move { dst, src } => {
                read(&written, src)?;
                write(&mut written, dst)?;
            }
            Instr::Constant {
                dst,
                constant: index,
            } => {
                constant(index)?;
                write(&mut written, dst)?;
            }
            Instr::Unspecified { dst } | Instr::Global { dst, .. } => write(&mut written, dst)?,
            Instr::Cell { dst, cell: index } => {
                cell(index)?;
                write(&mut written, dst)?;
            }
            Instr::CheckedCell {
                dst,
                cell: index,
                name,
            } => {
                cell(index)?;
                constant(name)?;
                write(&mut written, dst)?;
            }
            Instr::Capture {
                dst,
                capture: index,
            } => {
                capture(index)?;
                write(&mut written, dst)?;
            }
            Instr::CheckedCapture {
                dst,
                capture: index,
                name,
            } => {
                capture(index)?;
                constant(name)?;
                write(&mut written, dst)?;
            }
            Instr::MakeClosure { dst, code: index } => {
                let made = codes.get(index.index()).ok_or_else(|| {
                    format!("{instr:?} at {pc} names a code past the unit's codes")
                })?;
                for &source in made.captures.iter().flatten() {
                    match source {
                        CaptureSource::Local(register) => read(&written, register)?,
                        CaptureSource::Cell(index) => cell(index)?,
                        CaptureSource::Capture(index) => capture(index)?,
                    }
                }
                write(&mut written, dst)?;
            }
            Instr::SetGlobal { src, .. } | Instr::DefineGlobal { src, .. } => read(&written, src)?,
            Instr::UnbindGlobal { .. } => {}
            Instr::PatchCapture { closure, src, .. } => {
                read(&written, closure)?;
                read(&written, src)?;
            }
            Instr::SetCell { cell: index, src } | Instr::InitBox { cell: index, src } => {
                cell(index)?;
                read(&written, src)?;
            }
            Instr::CheckedSetCell {
                cell: index,
                src,
                name,
            } => {
                cell(index)?;
                constant(name)?;
                read(&written, src)?;
            }
            Instr::BoxCell { cell: index } | Instr::ClearCell { cell: index } => cell(index)?,
            Instr::SetCapture {
                capture: index,
                src,
            } => {
                capture(index)?;
                read(&written, src)?;
            }
            Instr::CheckedSetCapture {
                capture: index,
                src,
                name,
            } => {
                capture(index)?;
                constant(name)?;
                read(&written, src)?;
            }
            Instr::Add { dst, a, b }
            | Instr::Subtract { dst, a, b }
            | Instr::Multiply { dst, a, b }
            | Instr::Compare { dst, a, b, .. }
            | Instr::Eq { dst, a, b }
            | Instr::Cons { dst, a, b }
            | Instr::VectorRef { dst, a, b }
            | Instr::StringRef { dst, a, b }
            | Instr::CompareChars { dst, a, b, .. } => {
                read(&written, a)?;
                read(&written, b)?;
                write(&mut written, dst)?;
            }
            Instr::AddI { dst, a, .. }
            | Instr::SubtractI { dst, a, .. }
            | Instr::CompareI { dst, a, .. }
            | Instr::Car { dst, a }
            | Instr::Cdr { dst, a }
            | Instr::IsNull { dst, a }
            | Instr::IsPair { dst, a }
            | Instr::Not { dst, a }
            | Instr::VectorLength { dst, a }
            | Instr::StringLength { dst, a }
            | Instr::CharIs { dst, a, .. } => {
                read(&written, a)?;
                write(&mut written, dst)?;
            }
            Instr::VectorSet { a, b, c } => {
                read(&written, a)?;
                read(&written, b)?;
                read(&written, c)?;
            }
            Instr::Jump { target } => {
                if target as usize <= pc {
                    return Err(format!("the jump at {pc} goes back to {target}"));
                }
                jump(&written, pc, target)?;
                ends_path = true;
            }
            Instr::JumpBack { target } => {
                if target as usize > pc {
                    return Err(format!("the jump back at {pc} goes on to {target}"));
                }
                jump(&written, pc, target)?;
                ends_path = true;
            }
            Instr::JumpIfFalse { target, .. }
            | Instr::JumpUnless { target, .. }
            | Instr::JumpUnlessEq { target, .. }
            | Instr::JumpUnlessChars { target, .. }
            | Instr::JumpUnlessI { target, .. }
            | Instr::JumpUnlessCharsI { target, .. }
            | Instr::JumpUnlessNull { target, .. }
            | Instr::JumpUnlessPair { target, .. }
            | Instr::JumpUnlessDirect { target, .. }
            | Instr::JumpIfFalseBack { target, .. }
            | Instr::JumpUnlessBack { target, .. }
            | Instr::JumpUnlessIBack { target, .. }
            | Instr::JumpUnlessCharsBack { target, .. }
            | Instr::JumpUnlessCharsIBack { target, .. }
            | Instr::JumpUnlessNullBack { target, .. }
            | Instr::JumpUnlessPairBack { target, .. }
            | Instr::JumpUnlessEqBack { target, .. }
            | Instr::JumpUnlessDirectBack { target, .. } => {
                let backward = target as usize <= pc;
                let test = match instr.forward() {
                    Some(_) if !backward => {
                        return Err(format!("the test back at {pc} goes on to {target}"));
                    }
                    Some(test) => test,
                    None if backward => {
                        return Err(format!("the test at {pc} goes back to {target}"));
                    }
                    None => instr,
                };
                let registers = tested(test, directs).ok_or_else(|| {
                    format!("{instr:?} at {pc} names a direct call past the unit's")
                })?;
                for register in registers {
                    read(&written, register)?;
                }
                jump(&written, pc, target)?;
            }
            Instr::CallDirect { dst, first, call } => {
                let direct = directs.get(call.index()).ok_or_else(|| {
                    format!("{instr:?} at {pc} names a direct call past the unit's")
                })?;
                for argument in 0..direct.argc {
                    read(&written, first.plus(argument))?;
                }
                write(&mut written, dst)?;
            }
            Instr::Call { base, argc, .. } => {
                for argument in 0..=argc {
                    read(&written, base.plus(argument))?;
                }
                written.keep_through(base);
            }
            Instr::CallForValues {
                base,
                argc,
                receive,
            } => {
                for argument in 0..=argc {
                    read(&written, base.plus(argument))?;
                }
                written.keep_through(base);
                let reached = reaches_receive(instructions, pc + 1, base)?;
                if reached != receive as usize {
                    return Err(format!(
                        "{instr:?} at {pc} names the receive at {receive}, and reaches {reached}"
                    ));
                }
            }
            Instr::TailCall { base, argc } => {
                for argument in 0..=argc {
                    read(&written, base.plus(argument))?;
                }
                ends_path = true;
            }
            Instr::Return { src } => {
                read(&written, src)?;
                ends_path = true;
            }
            Instr::Receive {
                base,
                required,
                rest,
                formals,
            } => {
                read(&written, base)?;
                constant(formals)?;
                for register in 0..required + u32::from(rest) {
                    write(&mut written, base.plus(register))?;
                }
            }
        }
        if !ends_path {
            if ends.binary_search(&(pc + 1)).is_ok() {
                return Err(format!("{instr:?} at {pc} runs off the end of its clause"));
            }
            current = Some(written);
        }
    }
    match pending.keys().next() {
        Some(target) => Err(format!("a jump lands at {target}, past the code")),
        None => Ok(narrowed),
    }
}

/// The registers the conditional jump `test` reads, with `directs` the
/// unit's direct calls: `None` for any other instruction, and for a direct
/// call past the unit's.
fn tested(test: Instr, directs: &[DirectCall]) -> Option<Vec<Reg>> {
    match test {
        Instr::JumpIfFalse { src: a, .. }
        | Instr::JumpUnlessI { a, .. }
        | Instr::JumpUnlessCharsI { a, .. }
        | Instr::JumpUnlessNull { a, .. }
        | Instr::JumpUnlessPair { a, .. } => Some(vec![a]),
        Instr::JumpUnless { a, b, .. }
        | Instr::JumpUnlessEq { a, b, .. }
        | Instr::JumpUnlessChars { a, b, .. } => Some(vec![a, b]),
        Instr::JumpUnlessDirect { first, call, .. } => {
            let direct = directs.get(call.index())?;
            Some(
                (0..direct.argc)
                    .map(|argument| first.plus(argument))
                    .collect(),
            )
        }
        _ => None,
    }
}

/// The pc of the `Receive` that follows the call whose base is `call`, from
/// the pc `pc` on, past jumps and the move of a single value from `call`.
fn reaches_receive(instructions: &[Instr], mut pc: usize, call: Reg) -> Result<usize, String> {
    loop {
        match instructions.get(pc) {
            Some(Instr::Jump { target }) => pc = *target as usize,
            Some(Instr::Move { src, .. }) if *src == call => pc += 1,
            Some(Instr::Receive { .. }) => return Ok(pc),
            other => {
                return Err(format!(
                    "the values of a call for a receive reach {other:?}"
                ));
            }
        }
    }
}

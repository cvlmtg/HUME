//! Records (R7RS §5.5).
//!
//! A record type is a run-time object, which the report permits: "This may
//! be a run-time object or a purely syntactic representation." A record
//! procedure is a native whose code holds its type, where the collector
//! traces it, so a type lives while any of its records or procedures does.
//!
//! The expansion of `define-record-type` calls two kinds of native this
//! module makes: one that makes a new type each time it runs, so the form
//! is generative wherever it is evaluated, and one per procedure of the
//! form that makes that procedure for the type it is given.

use crate::code::Arity;
use crate::error::Error;
use crate::heap::{
    Heap, NativeCode, NativeHandle, RecordHandle, RecordOp, RecordProcedure, RecordSlot,
    RecordTypeHandle,
};
use crate::symbol::Symbol;
use crate::value::Value;

/// The record `value` is, with its slot, when it is a record of
/// `record_type`.
fn instance(
    heap: &Heap,
    value: Value,
    record_type: RecordTypeHandle,
) -> Option<(RecordHandle, &RecordSlot)> {
    let Value::Record(record) = value else {
        return None;
    };
    let slot = heap.record(record);
    (slot.record_type == record_type).then_some((record, slot))
}

/// The record type `value` stands for: the type itself, or the type of one
/// of its record procedures. A `define-record-type` expansion passes the
/// value of its ⟨name⟩, and each definition of the form binds a name to the
/// type or to a procedure of it, so a definition of the form that rebinds
/// ⟨name⟩ leaves it one of the two. Panics on any other value.
fn named_type(heap: &Heap, value: Value) -> RecordTypeHandle {
    let record_type = match value {
        Value::RecordType(record_type) => Some(record_type),
        Value::Native(native) => match &heap.native(native).code {
            NativeCode::Record { procedure, .. } => Some(procedure.record_type),
            NativeCode::Builtin { .. }
            | NativeCode::Op { .. }
            | NativeCode::Cxr { .. }
            | NativeCode::Function { .. }
            | NativeCode::Protocol { .. }
            | NativeCode::Parameter { .. }
            | NativeCode::Defaulting { .. }
            | NativeCode::Binding { .. }
            | NativeCode::Escape(_) => None,
        },
        _ => None,
    };
    record_type.expect("a record type's name is bound to the type or a procedure of it")
}

/// Runs the record procedure `procedure` on `arguments`, which its arity
/// accepts. R7RS §5.5: the constructor "returns a new record", whose fields
/// not named in the constructor have unspecified initial values; the
/// predicate "returns #t when given a value returned by the procedure bound
/// to ⟨constructor name⟩ and #f for everything else"; an accessor "returns
/// the current value of the corresponding field", and a modifier stores its
/// second argument there, "an unspecified value is returned". "It is an
/// error to pass an accessor a value which is not a record of the
/// appropriate type", and a modifier such a first argument: both raise.
pub(crate) fn call(
    heap: &mut Heap,
    procedure: NativeHandle,
    arguments: &[Value],
) -> Result<Value, Error> {
    let NativeCode::Record {
        procedure: RecordProcedure { record_type, op },
        ..
    } = &heap.native(procedure).code
    else {
        unreachable!("the VM runs only a record procedure's code here");
    };
    let record_type = *record_type;
    match op {
        RecordOp::Construct {
            fields,
            arguments: slots,
        } => {
            let mut fields = vec![Value::Unspecified; *fields];
            for (&slot, &argument) in slots.iter().zip(arguments) {
                fields[slot] = argument;
            }
            Ok(Value::Record(heap.alloc_record(record_type, fields)))
        }
        RecordOp::Predicate => Ok(Value::Bool(
            instance(heap, arguments[0], record_type).is_some(),
        )),
        &RecordOp::Access(index) => {
            let (_, slot) = record_of(heap, arguments[0], record_type)?;
            Ok(slot.fields[index])
        }
        &RecordOp::Modify(index) => {
            let (record, _) = record_of(heap, arguments[0], record_type)?;
            heap.record_set(record, index, arguments[1]);
            Ok(Value::Unspecified)
        }
    }
}

/// The record `value` is, with its slot, or `not a record of the type` when
/// it is no record of `record_type`.
fn record_of(
    heap: &Heap,
    value: Value,
    record_type: RecordTypeHandle,
) -> Result<(RecordHandle, &RecordSlot), Error> {
    instance(heap, value, record_type)
        .ok_or_else(|| Error::not_a_record_of(value, Value::RecordType(record_type)))
}

/// A native that makes a new record type called `name` each time it is
/// called. R7RS §5.5: "each use creates a new record type that is distinct
/// from all existing types".
pub(crate) fn type_maker(heap: &mut Heap, name: Symbol) -> Value {
    Value::Native(heap.alloc_native(
        Symbol::DEFINE_RECORD_TYPE,
        Arity::Exactly(0),
        move |heap, _, _| Ok(Value::RecordType(heap.alloc_record_type(name))),
    ))
}

/// A native that, called with a record type or a procedure of one, makes a
/// new record procedure of that type, called `name`, that runs `op`.
pub(crate) fn procedure_maker(heap: &mut Heap, name: Symbol, op: RecordOp) -> Value {
    Value::Native(heap.alloc_native(
        Symbol::DEFINE_RECORD_TYPE,
        Arity::Exactly(1),
        move |heap, _, arguments| {
            let record_type = named_type(heap, arguments[0]);
            let procedure = RecordProcedure {
                record_type,
                op: op.clone(),
            };
            let arity = procedure.op.arity();
            let code = NativeCode::Record { name, procedure };
            Ok(Value::Native(heap.alloc_native_slot(arity, code)))
        },
    ))
}

#[cfg(test)]
mod tests;

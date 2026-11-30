//! Records (R7RS §5.5).
//!
//! A record type is a run-time object, which the report permits: "This may
//! be a run-time object or a purely syntactic representation." A record
//! procedure is a native whose code holds its type, where the collector
//! traces it, so a type lives while any of its records or procedures does.
//!
//! The expansion of `define-record-type` calls a native this module makes,
//! which makes a new type and its procedures each time it runs, so the
//! form is generative wherever it is evaluated.

use crate::code::Closed;
use crate::error::Error;
use crate::heap::{
    Carried, Heap, NativeCode, NativeHandle, RecordHandle, RecordOp, RecordProcedure, RecordSlot,
    RecordTypeHandle,
};
use crate::lists;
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

/// Runs the record procedure `procedure` on `arguments`, or raises the
/// wrong-number error when its op takes no call of that many. R7RS §5.5: the constructor "returns a new record", whose fields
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
    let NativeCode::Carried(Carried::Record {
        procedure: RecordProcedure { record_type, op },
        ..
    }) = &heap.native(procedure).code
    else {
        unreachable!("the VM runs only a record procedure's code here");
    };
    let record_type = *record_type;
    match (op, arguments) {
        (
            RecordOp::Construct {
                fields,
                arguments: slots,
            },
            _,
        ) if slots.len() == arguments.len() => {
            let mut fields = vec![Value::Unspecified; *fields];
            for (&slot, &argument) in slots.iter().zip(arguments) {
                fields[slot] = argument;
            }
            Ok(Value::Record(heap.alloc_record(record_type, fields)))
        }
        (RecordOp::Predicate, &[value]) => {
            Ok(Value::Bool(instance(heap, value, record_type).is_some()))
        }
        (&RecordOp::Access(index), &[record]) => {
            let (_, slot) = record_of(heap, record, record_type)?;
            Ok(slot.fields[index])
        }
        (&RecordOp::Modify(index), &[record, value]) => {
            let (record, _) = record_of(heap, record, record_type)?;
            heap.record_set(record, index, value);
            Ok(Value::Unspecified)
        }
        _ => Err(Error::wrong_number_of_arguments(
            Value::Native(procedure),
            arguments.len(),
        )),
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

/// A native that, each time it is called, makes a new record type called
/// `name` and, for each of `procedures`, a record procedure of the type
/// with that name and operation, and returns the list of the type and the
/// procedures, in order. R7RS §5.5: "each use creates a new record type
/// that is distinct from all existing types".
pub(crate) fn definer(heap: &mut Heap, name: Symbol, procedures: Vec<(Symbol, RecordOp)>) -> Value {
    let define = Closed::Nullary(Box::new(move |heap| {
        let record_type = heap.alloc_record_type(name);
        let mut list = lists::Builder::default();
        list.push(heap, Value::RecordType(record_type));
        for (name, op) in &procedures {
            let procedure = RecordProcedure {
                record_type,
                op: op.clone(),
            };
            let code = NativeCode::Carried(Carried::Record {
                name: *name,
                procedure,
            });
            let procedure = Value::Native(heap.alloc_native_slot(code));
            list.push(heap, procedure);
        }
        Ok(list.finish(heap, Value::EmptyList))
    }));
    Value::Native(heap.alloc_closed(Symbol::DEFINE_RECORD_TYPE, define))
}

#[cfg(test)]
mod tests;

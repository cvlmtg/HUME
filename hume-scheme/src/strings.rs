//! Strings (§6.7).

use crate::error::Error;
use crate::heap::StringHandle;
use crate::value::Value;

/// `value` as a string, for an argument whose template is string.
pub(crate) fn string(value: Value) -> Result<StringHandle, Error> {
    match value {
        Value::String(string) => Ok(string),
        _ => Err(Error::not_a_string(value)),
    }
}

//! What a native does with the arguments it is given.
//!
//! Each decoder takes the heap, the argument and the parameter's name, and
//! refuses with an error that names the parameter and the kind it expected,
//! with the refused value as its irritant.

use std::borrow::Cow;
use std::path::PathBuf;

use hume_scheme::{Error, Heap, Opaque, Value};

use super::{ScriptCtx, keep};
use crate::builtins::args::format_symbol_choices;
use crate::json::{JsonHandle, Seg};
use crate::types::{DocSpan, Params};
use crate::{Callback, DocPos, DocRange, DocUri};

/// The deepest nesting of arrays and objects `serde_json` parses, so no
/// deeper JSON reaches a server.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "no shipped native encodes params")
)]
const MAX_JSON_DEPTH: usize = 127;

/// What a decoder expects when it is given a value that is no `Self`. Each
/// handle type sets it in its row of `script_value!`.
pub(crate) trait OpaqueKind {
    const KIND: &'static str;
}

/// The refusal of `value` for `parameter`, which expected `kind`.
fn refuse(parameter: &str, kind: &str, value: Value) -> Error {
    Error::new(format!("{parameter}: expected {kind}"), [value])
}

/// A procedure for a native to call later with `arguments` arguments,
/// rooted and credited to the code `ctx` is running.
pub(super) fn callback(
    heap: &Heap,
    value: Value,
    parameter: &str,
    arguments: usize,
    ctx: &ScriptCtx<'_>,
) -> Result<Callback, Error> {
    match heap.accepts(value, arguments) {
        None => Err(refuse(parameter, "a procedure", value)),
        Some(false) => Err(refuse(
            parameter,
            &format!(
                "a procedure that accepts {arguments} {}",
                if arguments == 1 {
                    "argument"
                } else {
                    "arguments"
                }
            ),
            value,
        )),
        Some(true) => Ok(Callback::new(keep(heap, value), ctx.provenance())),
    }
}

/// The text of the string `value`, borrowed from the heap when its storage
/// is UTF-8.
pub(super) fn string<'h>(
    heap: &'h Heap,
    value: Value,
    parameter: &str,
) -> Result<Cow<'h, str>, Error> {
    match value {
        Value::String(string) => Ok(heap.string(string).to_str()),
        _ => Err(refuse(parameter, "a string", value)),
    }
}

/// The name of the symbol `value`.
pub(super) fn symbol<'h>(heap: &'h Heap, value: Value, parameter: &str) -> Result<&'h str, Error> {
    match value {
        Value::Symbol(symbol) => Ok(heap.symbol_name(symbol)),
        _ => Err(refuse(parameter, "a symbol", value)),
    }
}

/// What `choices` pairs with the name of the symbol `value`.
pub(super) fn symbol_of<T: Copy>(
    heap: &Heap,
    value: Value,
    parameter: &str,
    choices: &[(&str, T)],
) -> Result<T, Error> {
    let found = match value {
        Value::Symbol(symbol) => {
            let name = heap.symbol_name(symbol);
            choices.iter().find(|(choice, _)| *choice == name)
        }
        _ => None,
    };
    match found {
        Some(&(_, chosen)) => Ok(chosen),
        None => {
            let names: Vec<&str> = choices.iter().map(|(name, _)| *name).collect();
            Err(refuse(parameter, &format_symbol_choices(&names), value))
        }
    }
}

/// The exact integer `value`.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "no shipped native takes a signed integer")
)]
pub(super) fn integer(value: Value, parameter: &str) -> Result<i64, Error> {
    match value {
        Value::Fixnum(n) => Ok(n),
        _ => Err(refuse(parameter, "an exact integer", value)),
    }
}

/// The exact integer `value`, which is not negative.
pub(super) fn non_negative(value: Value, parameter: &str) -> Result<usize, Error> {
    match value {
        Value::Fixnum(n) => {
            usize::try_from(n).map_err(|_| refuse(parameter, "a non-negative exact integer", value))
        }
        _ => Err(refuse(parameter, "a non-negative exact integer", value)),
    }
}

/// The boolean `value`.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "no shipped native takes a boolean")
)]
pub(super) fn boolean(value: Value, parameter: &str) -> Result<bool, Error> {
    match value {
        Value::Bool(b) => Ok(b),
        _ => Err(refuse(parameter, "a boolean", value)),
    }
}

/// `None` for `#f`, and what `decode` makes of any other `value`.
pub(super) fn optional<T>(
    value: Value,
    decode: impl FnOnce(Value) -> Result<T, Error>,
) -> Result<Option<T>, Error> {
    match value {
        Value::Bool(false) => Ok(None),
        value => decode(value).map(Some),
    }
}

/// The elements of the proper list `value`.
pub(super) fn list(heap: &Heap, value: Value, parameter: &str) -> Result<Vec<Value>, Error> {
    heap.list(value)
        .map_err(|_| refuse(parameter, "a proper list", value))
}

/// The strings of the proper list `value`.
pub(super) fn strings(heap: &Heap, value: Value, parameter: &str) -> Result<Vec<String>, Error> {
    list(heap, value, parameter)?
        .into_iter()
        .map(|item| string(heap, item, parameter).map(Cow::into_owned))
        .collect()
}

/// The `("KEY" . "VALUE")`-shaped entries of the proper list `value`, each a
/// pair of strings. `shape` names the entry in the refusal of one that is no
/// pair.
pub(super) fn string_pairs(
    heap: &Heap,
    value: Value,
    parameter: &str,
    shape: &str,
) -> Result<Vec<(String, String)>, Error> {
    list(heap, value, parameter)?
        .into_iter()
        .map(|entry| {
            let Value::Pair(pair) = entry else {
                return Err(refuse(
                    parameter,
                    &format!("each entry to be {shape}"),
                    entry,
                ));
            };
            Ok((
                string(heap, heap.car(pair), parameter)?.into_owned(),
                string(heap, heap.cdr(pair), parameter)?.into_owned(),
            ))
        })
        .collect()
}

/// The entries of the hashmap `value`, whatever its comparator: each key's
/// text and its value.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "no shipped native takes a hashmap")
)]
pub(super) fn hashmap<'h>(
    heap: &'h Heap,
    value: Value,
    parameter: &str,
) -> Result<Vec<(Cow<'h, str>, Value)>, Error> {
    let refused = || refuse(parameter, "a hashmap with symbol or string keys", value);
    heap.hashmap_entries(value)
        .map_err(|_| refused())?
        .map(|(key, value)| match key {
            Value::Symbol(symbol) => Ok((Cow::Borrowed(heap.symbol_name(symbol)), value)),
            Value::String(string) => Ok((heap.string(string).to_str(), value)),
            _ => Err(refused()),
        })
        .collect()
}

/// The path the string `value` spells, as it is.
pub(super) fn path(heap: &Heap, value: Value, parameter: &str) -> Result<PathBuf, Error> {
    match value {
        Value::String(string) => Ok(PathBuf::from(&*heap.string(string).to_str())),
        _ => Err(refuse(parameter, "a string path", value)),
    }
}

/// A step of a path into a JSON handle: a string or symbol is an object
/// key, a non-negative exact integer an array index.
pub(super) fn json_segment(heap: &Heap, value: Value, parameter: &str) -> Result<Seg, Error> {
    let index = match value {
        Value::String(_) => {
            return string(heap, value, parameter).map(|key| Seg::Key(key.as_ref().into()));
        }
        Value::Symbol(_) => return symbol(heap, value, parameter).map(|key| Seg::Key(key.into())),
        Value::Fixnum(n) => usize::try_from(n).ok(),
        _ => None,
    };
    index.map(Seg::Index).ok_or_else(|| {
        refuse(
            parameter,
            "a string or symbol key or a non-negative exact integer index",
            value,
        )
    })
}

/// The `T` the opaque value `value` holds, cloned out.
pub(super) fn opaque<T: Opaque + OpaqueKind + Clone>(
    heap: &Heap,
    value: Value,
    parameter: &str,
) -> Result<T, Error> {
    heap.opaque::<T>(value)
        .cloned()
        .ok_or_else(|| refuse(parameter, T::KIND, value))
}

/// The request params the Scheme data `value` encodes: a symbol is its name,
/// except `null`, which is JSON `null`; a list is an array; a hashmap is an
/// object; a handle is its JSON or its position. A boolean is refused as the
/// whole argument, so a caller's `#f` for "absent" never reaches a server as
/// `false`.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "no shipped native encodes params")
)]
pub(super) fn params(heap: &Heap, value: Value, parameter: &str) -> Result<Params, Error> {
    match value {
        Value::Bool(_) => Err(refuse(parameter, "a hashmap or JSON handle", value)),
        value => encode(heap, value, parameter, 0),
    }
}

/// `value` as params, `depth` containers below the argument.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "no shipped native encodes params")
)]
fn encode(heap: &Heap, value: Value, parameter: &str, depth: usize) -> Result<Params, Error> {
    let unconvertible = |kind: &str| {
        Error::new(
            format!("{parameter}: cannot convert {kind} to JSON"),
            [value],
        )
    };
    let json = |json: serde_json::Value| Ok(Params::Json(json));
    let nested = |inner: Value| encode(heap, inner, parameter, depth + 1);
    match value {
        Value::Bool(b) => json(b.into()),
        Value::Fixnum(n) => json(n.into()),
        Value::Flonum(x) => serde_json::Number::from_f64(x)
            .map(|n| Params::Json(n.into()))
            .ok_or_else(|| unconvertible("a non-finite number")),
        Value::String(string) => json(heap.string(string).to_str().into_owned().into()),
        Value::Symbol(symbol) => match heap.symbol_name(symbol) {
            "null" => json(serde_json::Value::Null),
            name => json(name.into()),
        },
        Value::EmptyList | Value::Pair(_) | Value::Hashmap(_) if depth >= MAX_JSON_DEPTH => {
            Err(unconvertible(&format!(
                "a value nested deeper than {MAX_JSON_DEPTH} levels"
            )))
        }
        Value::EmptyList | Value::Pair(_) => {
            let items = heap
                .list(value)
                .map_err(|_| unconvertible("an improper or circular list"))?;
            let items: Result<Vec<Params>, Error> = items.into_iter().map(nested).collect();
            Ok(Params::array(items?))
        }
        Value::Hashmap(_) => {
            let entries: Result<Vec<(String, Params)>, Error> = hashmap(heap, value, parameter)?
                .into_iter()
                .map(|(key, entry)| Ok((key.into_owned(), nested(entry)?)))
                .collect();
            Ok(Params::object(entries?))
        }
        Value::Opaque(_) => {
            if let Some(handle) = heap.opaque::<JsonHandle>(value) {
                json(handle.value().clone())
            } else if let Some(&uri) = heap.opaque::<DocUri>(value) {
                Ok(Params::Doc(DocSpan::Uri(uri)))
            } else if let Some(&pos) = heap.opaque::<DocPos>(value) {
                Ok(Params::Doc(DocSpan::Pos(pos)))
            } else if let Some(&range) = heap.opaque::<DocRange>(value) {
                Ok(Params::Doc(DocSpan::Range(range)))
            } else {
                Err(unconvertible("an opaque value"))
            }
        }
        Value::Char(_) => Err(unconvertible("a character")),
        Value::Unspecified => Err(unconvertible("an unspecified value")),
        Value::Eof => Err(unconvertible("the end-of-file object")),
        Value::Keyword(_) => Err(unconvertible("a keyword")),
        Value::Vector(_) => Err(unconvertible("a vector")),
        Value::Bytevector(_) => Err(unconvertible("a bytevector")),
        Value::Native(_) | Value::Closure(_) => Err(unconvertible("a procedure")),
        Value::Record(_) => Err(unconvertible("a record")),
        Value::RecordType(_) => Err(unconvertible("a record type")),
        Value::ErrorObject(_) => Err(unconvertible("an error object")),
        Value::Promise(_) => Err(unconvertible("a promise")),
        Value::Comparator(_) => Err(unconvertible("a comparator")),
        Value::Mapping(_) => Err(unconvertible("a mapping")),
        Value::Set(_) => Err(unconvertible("a set")),
        Value::Bag(_) => Err(unconvertible("a bag")),
        Value::Environment(_) => Err(unconvertible("an environment")),
        Value::Port(_) => Err(unconvertible("a port")),
        Value::Box(_) => Err(unconvertible("a box")),
    }
}

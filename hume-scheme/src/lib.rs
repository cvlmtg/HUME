//! HUME's Scheme implementation, an R7RS-small interpreter.
//!
//! [`Interpreter`] is the embedding API: it evaluates source text and hands
//! back values and errors.
//!
//! `docs/R7RS.md` holds its target and its cross-module design.

#![forbid(unsafe_code)]
#![deny(clippy::print_stdout, clippy::print_stderr, clippy::dbg_macro)]
#![deny(rustdoc::broken_intra_doc_links)]
#![deny(rustdoc::private_intra_doc_links)]

mod booleans;
mod boxes;
mod builtin;
mod bytevectors;
mod case;
mod chars;
mod code;
mod comparators;
mod compiler;
mod control;
mod embedding;
mod equivalence;
mod error;
mod features;
mod flonum;
mod globals;
mod heap;
mod host;
mod interpreter;
mod interrupt;
mod keywords;
mod library;
mod lists;
mod maps;
mod number_text;
mod numbers;
mod opaque;
mod operation;
mod owner;
mod ports;
mod printer;
#[cfg(test)]
mod probes;
mod range_table;
mod reader;
mod records;
mod sequence;
mod sorting;
mod strings;
mod symbol;
mod symbols;
#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
mod toplevel;
mod value;
mod vectors;
mod vm;

pub use code::Arity;
pub use embedding::{Bound, BoundNative, Embedding, NamedParameter, Native, NativeFn, Parameters};
pub use error::{Error, ErrorKind, ExitStatus, Halt, Location, Position};
pub use heap::{
    BagHandle, BoxHandle, BytevectorHandle, ClosureHandle, ComparatorHandle, EnvironmentHandle,
    ErrorObjectHandle, HashmapHandle, Heap, MappingHandle, NativeHandle, OpaqueHandle, PairHandle,
    PortHandle, PromiseHandle, RecordHandle, RecordTypeHandle, Rooted, SetHandle, StringChars,
    StringHandle, StringText, VectorHandle, Writable,
};
pub use host::Host;
pub use interpreter::{Fresh, Interpreter};
pub use interrupt::Interrupter;
pub use library::{LibraryNamePart, provided_libraries};
pub use opaque::Opaque;
pub use printer::{PrintMode, Printed, print};
#[cfg(any(test, feature = "test-util"))]
pub use reader::datum_ends;
pub use reader::{Bracket, Construct, ReadError, ReadErrorKind, Reader, SpanTable};
pub use symbol::Symbol;
pub use value::Value;

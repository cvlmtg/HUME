//! HUME's Scheme implementation, an R7RS-small interpreter.
//!
//! `docs/R7RS.md` holds its target and its cross-module design.

#![forbid(unsafe_code)]
#![deny(rustdoc::broken_intra_doc_links)]
#![deny(rustdoc::private_intra_doc_links)]

mod fold;
mod heap;
mod owner;
mod printer;
mod reader;
mod symbol;
#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
mod value;

pub use heap::{
    BytevectorHandle, Heap, IndexOutOfRange, PairHandle, Rooted, StringHandle, VectorHandle,
};
pub use printer::{PrintMode, print};
pub use reader::{Construct, ReadError, ReadErrorKind, Reader, SpanTable};
pub use symbol::{Symbol, SymbolTable};
pub use value::Value;

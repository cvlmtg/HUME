//! HUME's Scheme implementation, an R7RS-small interpreter.
//!
//! `docs/R7RS.md` holds its target and its cross-module design.

#![forbid(unsafe_code)]
#![deny(rustdoc::broken_intra_doc_links)]
#![deny(rustdoc::private_intra_doc_links)]

mod heap;
mod symbol;
mod value;

pub use heap::{Heap, IndexOutOfRange, PairHandle, Rooted, VectorHandle};
pub use symbol::{Symbol, SymbolTable};
pub use value::Value;

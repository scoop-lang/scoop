//! WebAssembly GC signature planning, definition emission and final assembly.
//! Only the assembler assigns module indices. This crate has no LLVM or MIR input.

use scoop_identity::{PersistentCallableBodyId as BodyId, PersistentExactTypeId as Exact};
use scoop_lir::{self as lir, wasm::*};
use wasm_encoder as enc;

mod abi;
mod assembly;
mod body;

pub use abi::plan;
pub use assembly::assemble;
pub use body::emit;

#[derive(Debug, Clone, Eq, PartialEq)]
pub enum Error {
    MissingHeapType(Exact),
    MissingFunction(BodyId),
    DuplicateFunction(BodyId),
    ConflictingHeapType(Exact),
    MissingEntry,
    DuplicateEntry,
    TargetMismatch,
    IndexOverflow,
    InvalidSignature(&'static str),
    InvalidBody(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "WebAssembly GC: {self:?}")
    }
}

impl std::error::Error for Error {}

fn index(n: usize) -> Result<u32, Error> {
    u32::try_from(n).map_err(|_| Error::IndexOverflow)
}

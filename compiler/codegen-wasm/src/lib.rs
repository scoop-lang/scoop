//! WebAssembly GC signature planning, definition emission and final assembly.
//! Only the assembler assigns module indices. This crate has no LLVM or MIR input.

use scoop_lir::{self as lir, wasm::*};
use wasm_encoder as enc;

mod abi;
mod assembly;
mod body;

pub use abi::plan;
pub use assembly::{Assembly, assemble};
pub use body::emit;

#[derive(Debug, Clone, Eq, PartialEq)]
pub enum Error {
    InvalidGlobal(StaticRef),
    MissingConstant(ConstantRef),
    ConflictingConstant(ConstantRef),
    MissingHeapType(TypeRef),
    MissingFunction(BodyRef),
    DuplicateFunction(BodyRef),
    ConflictingHeapType(TypeRef),
    ConflictingSignature(BodyRef),
    TargetMismatch,
    IndexOverflow,
    SignatureLimit {
        name: String,
        vector: &'static str,
        actual: usize,
        limit: usize,
    },
    InvalidSignature(&'static str),
    InvalidBody(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SignatureLimit {
                name,
                vector,
                actual,
                limit,
            } => write!(
                f,
                "WebAssembly GC function `{name}` requires {actual} physical {vector}, exceeding the supported engine limit of {limit}"
            ),
            _ => write!(f, "WebAssembly GC: {self:?}"),
        }
    }
}

impl std::error::Error for Error {}

fn index(n: usize) -> Result<u32, Error> {
    u32::try_from(n).map_err(|_| Error::IndexOverflow)
}

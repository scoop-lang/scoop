//! LLVM-independent part of codegen: classify complete physical call signatures.
//! The production driver reaches this through scoop-codegen. Lowering's tests
//! use the same classifier without loading LLVM or another lowering stage.

use scoop_lir as lir;

mod aggregate;
mod c;
mod layout;
mod registers;
mod scoop;

pub use aggregate::indirect_passing;
pub use c::c_integer_extension;

pub use lir::ProcedureAbi;

fn procedure_abi(target: lir::LirTargetProfile) -> Result<ProcedureAbi, AbiPlanError> {
    scoop_target_data::definition(target.id())
        .filter(|definition| definition.selection.target() == target)
        .map(|_| target.procedure_abi())
        .ok_or(AbiPlanError::UnsupportedTarget(target.id()))
}

pub fn plan(input: &lir::AbiPlanningInput) -> Result<lir::AbiPlanSet, AbiPlanError> {
    let abi = procedure_abi(input.target)?;
    input
        .try_plan(
            |request| scoop::classify(input, request, abi),
            |request| c::classify(input, request, abi),
        )
        .map_err(AbiPlanError::Value)
}

#[cfg(test)]
mod tests;

#[derive(Debug)]
pub enum AbiPlanError {
    UnsupportedTarget(lir::TargetProfileId),
    Value(lir::ValueBindingError),
}

impl From<lir::ValueBindingError> for AbiPlanError {
    fn from(error: lir::ValueBindingError) -> Self {
        Self::Value(error)
    }
}
impl std::fmt::Display for AbiPlanError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnsupportedTarget(id) => write!(
                formatter,
                "unsupported ABI planning target {}/{}",
                id.canonical_name(),
                id.major_version()
            ),
            Self::Value(error) => write!(formatter, "{error:?}"),
        }
    }
}
impl std::error::Error for AbiPlanError {}

use scoop_lir as lir;
use scoop_mir as mir;

use crate::{LoweringContext, StorageResult, lir_type, storage};

mod leaves;
pub(crate) mod plans;
pub(crate) mod prepare;
pub(crate) use leaves::scalar_carrier;

#[cfg(test)]
mod tests_support;
#[cfg(test)]
pub(crate) use tests_support::{classify_argument, classify_signature};

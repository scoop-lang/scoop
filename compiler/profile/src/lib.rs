//! Profiling data shared by compiler stages and the PGO command.
//!
//! This crate performs no I/O and does not depend on LLVM or lowering stages.

use serde::{Deserialize, Serialize};

mod calls;
mod digest;
mod feedback;
mod instrumentation;
mod layout;
mod mapping;
mod physical;
mod receivers;
mod summary;
mod usage;

pub use calls::InlinedCall;
pub use digest::{BodyId, Fingerprint, ProfileConeId};
pub use feedback::{Count, Feedback, Frequency, MissingCount};
pub use layout::{HotCall, function_order};
pub use mapping::{
    BodyKey, BodyLayout, Counter, IndexedRecord, InlineOrigin, Location, Position, PositionKind,
    ProfileIndex, ProfileMap, Record, SCHEMA, SwitchEdges,
};
pub use physical::{BlockObservation, CounterSource, Observation, Relation};
pub use receivers::{
    ReceiverCoverage, ReceiverData, ReceiverDistribution, ReceiverLocation, ReceiverMap,
    ReceiverSite,
};
pub use summary::{BlockPercentile, HeatClass, ProgramSummary};
pub use usage::{FeedbackConsumer, UseSummary};

/// Whether the produced machine code contains runtime counters.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Instrumentation {
    #[default]
    Off,
    Generate,
}

#[cfg(test)]
mod tests;

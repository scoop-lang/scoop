//! Profiling data shared by compiler stages and the PGO command.
//!
//! This crate performs no I/O and does not depend on LLVM or lowering stages.

use serde::{Deserialize, Serialize};

mod calls;
mod copy_lengths;
mod digest;
mod feedback;
mod instrumentation;
mod layout;
mod mapping;
mod physical;
mod receivers;
mod samples;
mod summary;
mod usage;

pub use calls::InlinedCall;
pub use copy_lengths::CopyLengths;
pub use digest::{BodyId, Fingerprint, ProfileConeId};
pub use feedback::{Count, Feedback, Frequency, MissingCount};
pub use instrumentation::CounterLayout;
pub use layout::{HotCall, function_order};
pub use mapping::{
    BodyKey, BodyLayout, Counter, IndexedRecord, InlineOrigin, Location, Position, PositionKind,
    ProfileIndex, ProfileMap, Record, SCHEMA, SwitchEdges,
};
pub use physical::{BlockObservation, CounterSource, Observation, Relation};
pub use receivers::{
    CallableDistribution, ClosureTarget, ReceiverCoverage, ReceiverData, ReceiverDistribution,
    ReceiverLocation, ReceiverMap, ReceiverSite, TargetCounts,
};
pub use samples::{
    SampleCall, SampleFeedback, SampleFunction, SampleIndex, SampleKind, SampleWeight,
};
pub use summary::{BlockPercentile, HeatClass, LoopUnroll, ProgramSummary};
pub use usage::{FeedbackConsumer, UseSummary};

/// Physical training layout and explicit feedback transformations.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProfileOptimizations {
    pub counter_layout: CounterLayout,
    pub switch_weights: bool,
    pub loop_unroll: bool,
    pub callable_targets: bool,
    pub copy_lengths: bool,
}

impl ProfileOptimizations {
    pub const NONE: Self = Self {
        counter_layout: CounterLayout::Local,
        switch_weights: false,
        loop_unroll: false,
        callable_targets: false,
        copy_lengths: false,
    };

    pub const fn feedback_bits(self) -> u64 {
        self.switch_weights as u64
            | (self.loop_unroll as u64) << 1
            | (self.callable_targets as u64) << 2
            | (self.copy_lengths as u64) << 3
    }

    pub const fn bits(self) -> u64 {
        self.feedback_bits() | (self.counter_layout as u64) << 4
    }

    pub fn from_bits(bits: u64) -> Option<Self> {
        let counter_layout = match bits >> 4 {
            0 => CounterLayout::Local,
            1 => CounterLayout::Direct,
            2 => CounterLayout::Tree,
            _ => return None,
        };
        Some(Self {
            counter_layout,
            switch_weights: bits & 1 != 0,
            loop_unroll: bits & 2 != 0,
            callable_targets: bits & 4 != 0,
            copy_lengths: bits & 8 != 0,
        })
    }
}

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

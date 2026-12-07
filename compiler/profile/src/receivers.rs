//! The run-local numeric probe and its persistent, emitting-Cone-qualified call.
use crate::{BodyId, Counter, ProfileConeId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReceiverLocation {
    pub cone: ProfileConeId,
    pub call: Counter,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReceiverMap {
    pub cone: ProfileConeId,
    pub sites: Vec<ReceiverSite>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub callable_targets: Vec<ClosureTarget>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReceiverSite {
    pub probe: u64,
    pub call: Option<Counter>,
    /// Runtime projection of the exact function view used for this callback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub callable_signature: Option<u64>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClosureTarget {
    pub signature: u64,
    pub closure: u64,
    pub body: BodyId,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TargetCounts {
    pub bodies: BTreeMap<BodyId, u64>,
    pub unmapped: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CallableDistribution {
    pub location: ReceiverLocation,
    pub counts: TargetCounts,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReceiverDistribution {
    pub location: ReceiverLocation,
    pub types: BTreeMap<u64, u64>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReceiverData {
    pub sites: Vec<ReceiverDistribution>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub callables: Vec<CallableDistribution>,
    pub missing_observations: u64,
    pub ambiguous_observations: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct ReceiverCoverage {
    pub observed_sites: usize,
    pub observed_callable_sites: usize,
    pub unmapped_callable_observations: u128,
    pub missing_observations: u64,
    pub ambiguous_observations: u64,
}

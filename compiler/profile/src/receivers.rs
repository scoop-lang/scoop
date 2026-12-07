//! The run-local numeric probe and its persistent, emitting-Cone-qualified call.
use crate::{Counter, ProfileConeId};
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
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReceiverSite {
    pub probe: u64,
    pub call: Option<Counter>,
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
    pub missing_observations: u64,
    pub ambiguous_observations: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct ReceiverCoverage {
    pub observed_sites: usize,
    pub missing_observations: u64,
    pub ambiguous_observations: u64,
}

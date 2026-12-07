//! Relative CPU observations and their source coordinates in a Release image.
use crate::{BodyId, BodyKey};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SampleFunction {
    pub key: BodyKey,
    pub name: String,
    pub line: u32,
    pub calls: Vec<SampleCall>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SampleCall {
    pub offset: u32,
    pub position: u32,
    pub target: Option<BodyId>,
}

/// Relative sample mass. It has no conversion to an execution count.
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SampleWeight(pub u64);

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SampleIndex {
    pub schema: u32,
    pub kind: SampleKind,
    pub target: String,
    pub build_id: String,
    pub functions: Vec<(BodyKey, SampleWeight)>,
    pub sites: Vec<(crate::Counter, SampleWeight)>,
    pub unmapped_weight: u64,
    pub ambiguous_weight: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SampleKind {
    CpuSamples,
}

#[derive(Debug)]
pub struct SampleFeedback {
    pub index: SampleIndex,
    pub weights: std::collections::BTreeMap<crate::Counter, SampleWeight>,
    hottest: SampleWeight,
}

impl SampleFeedback {
    pub fn new(index: SampleIndex) -> Result<Self, String> {
        if index.schema != 1 {
            return Err(format!(
                "unsupported CPU sample index schema {}",
                index.schema
            ));
        }
        let weights: std::collections::BTreeMap<_, _> = index.sites.iter().cloned().collect();
        if weights.len() != index.sites.len() {
            return Err("duplicate CPU sample call site".into());
        }
        let hottest = weights.values().copied().max().unwrap_or_default();
        Ok(Self {
            index,
            weights,
            hottest,
        })
    }

    pub fn hot(&self, weight: SampleWeight) -> bool {
        weight.0 != 0 && weight.0 >= self.hottest.0.div_ceil(8)
    }
}

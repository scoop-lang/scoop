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

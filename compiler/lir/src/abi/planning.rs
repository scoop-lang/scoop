//! Complete layout and logical signature inputs for target ABI planning.

use la_arena::{Arena, Idx};

use crate::{
    AbiCarrier, CType, DirectCSignature, LirTargetProfile, NativeValue, ScoopAbiSignature,
    ZeroSizedValue,
};

/// Scalar leaves are meaningful only for reference-free aggregates. A scanned
/// aggregate remains complete storage input without inventing scalar leaves.
#[derive(Clone, Debug)]
pub enum NativeAbiStorage {
    ZeroSized(ZeroSizedValue),
    Scalar {
        value: NativeValue,
        carrier: AbiCarrier,
    },
    Interface(NativeValue),
    Aggregate {
        value: NativeValue,
        fields: Vec<AbiAggregateField>,
    },
    ScannedAggregate(NativeValue),
    /// Shared tagged payload storage, whose scalar contents are integer bytes.
    IntegerStorage(NativeValue),
}

/// The backend receives the logical identity even when carriers coincide.
#[derive(Clone, Debug)]
pub struct AbiPlanningValue<S = NativeAbiStorage> {
    pub shape: crate::ValueShape,
    pub storage: S,
}

pub type AbiPlanningValueId<S = NativeAbiStorage> = Idx<AbiPlanningValue<S>>;

#[derive(Clone, Copy, Debug)]
pub struct AbiAggregateField {
    pub offset: u64,
    pub access_alignment: u64,
    pub value: AbiPlanningValueId,
}

#[derive(Clone, Copy, Debug)]
pub enum LogicalAbiResult {
    Void,
    Value(AbiPlanningValueId),
}

#[derive(Clone, Debug)]
pub struct ScoopAbiRequest {
    pub arguments: Vec<AbiPlanningValueId>,
    pub result: LogicalAbiResult,
}

pub type ScoopAbiRequestId = Idx<ScoopAbiRequest>;

#[derive(Clone, Debug)]
pub struct CAbiValueInput<S = NativeAbiStorage> {
    pub value: AbiPlanningValueId<S>,
    pub ty: CType,
}

#[derive(Clone, Debug)]
pub enum LogicalCAbiResult<S = NativeAbiStorage> {
    Void,
    Value(CAbiValueInput<S>),
}

#[derive(Clone, Debug)]
pub struct CAbiRequest<S = NativeAbiStorage> {
    pub arguments: Vec<CAbiValueInput<S>>,
    pub result: LogicalCAbiResult<S>,
}

pub type CAbiRequestId = Idx<CAbiRequest>;

#[derive(Clone, Debug)]
pub struct AbiPlanningInput {
    pub target: LirTargetProfile,
    pub values: Arena<AbiPlanningValue>,
    pub scoop: Arena<ScoopAbiRequest>,
    pub c: Arena<CAbiRequest>,
}

/// Each arena retains the corresponding request arena's order. These are
/// fully classified signatures, never defaults or slots to fill during LIR.
pub struct AbiPlanSet {
    scoop: Arena<ScoopAbiSignature>,
    c: Arena<DirectCSignature>,
}

impl AbiPlanningInput {
    /// Classify both request arenas in their original order. A failed request
    /// aborts the entire set before any signature can be consumed.
    pub fn try_plan<E>(
        &self,
        scoop: impl FnMut(&ScoopAbiRequest) -> Result<ScoopAbiSignature, E>,
        c: impl FnMut(&CAbiRequest) -> Result<DirectCSignature, E>,
    ) -> Result<AbiPlanSet, E> {
        Ok(AbiPlanSet {
            scoop: self.scoop.values().map(scoop).collect::<Result<_, _>>()?,
            c: self.c.values().map(c).collect::<Result<_, _>>()?,
        })
    }
}

impl AbiPlanSet {
    pub fn scoop(&self, request: ScoopAbiRequestId) -> &ScoopAbiSignature {
        &self.scoop[Idx::from_raw(request.into_raw())]
    }

    pub fn c(&self, request: CAbiRequestId) -> &DirectCSignature {
        &self.c[Idx::from_raw(request.into_raw())]
    }
}

//! Optional local observations, excluded from MIR metadata and code identity.

use crate::{BlockId, CallTarget, Callee, FunctionId, SourceSpan, Type};

#[derive(Debug, Default)]
pub struct OptimizationReport {
    pub inlining: bool,
    pub allocation_elision: bool,
    pub rounds: usize,
    pub converged: bool,
    pub events: Vec<OptimizationEvent>,
    pub branches: Vec<BranchFeedback>,
    pub switches: Vec<SwitchFeedback>,
    pub loop_trips: Vec<LoopTripFeedback>,
}

#[derive(Debug)]
pub struct LoopTripFeedback {
    pub function: String,
    pub header: BlockId,
    pub entries: u64,
    pub backedges: u64,
    pub heat: scoop_profile::HeatClass,
    pub preference: Option<scoop_profile::LoopUnroll>,
}

#[derive(Debug)]
pub struct SwitchFeedback {
    pub function: String,
    pub block: BlockId,
    /// Default first, followed by the switch's current case order.
    pub edges: Vec<(Option<u64>, scoop_profile::Counter, scoop_profile::Count)>,
    pub weights: Option<Vec<u32>>,
    pub ambiguous: bool,
}

#[derive(Debug)]
pub struct BranchFeedback {
    pub function: String,
    pub block: BlockId,
    pub edges: [scoop_profile::Counter; 2],
    pub counts: [scoop_profile::Count; 2],
    pub weights: Option<[u32; 2]>,
    pub ambiguous: bool,
}

#[derive(Debug)]
pub struct OptimizationEvent {
    pub round: usize,
    pub site: OptimizationSite,
    pub decision: OptimizationDecision,
}

/// Coordinates refer to the body at the instant of the observation.
#[derive(Debug)]
pub struct OptimizationSite {
    pub function: FunctionId,
    pub block: BlockId,
    pub statement: usize,
    pub span: SourceSpan,
    pub inline_path: Vec<Callee>,
    pub profile_inlined_at: Vec<scoop_profile::InlineOrigin>,
}

#[derive(Debug)]
pub enum OptimizationDecision {
    Inline {
        target: CallTarget<()>,
        outcome: InlineOutcome,
        estimate: Option<Box<InlineEstimate>>,
        heat: InlineHeat,
    },
    StringFusion {
        heat: InlineHeat,
        fused: bool,
        parts: usize,
        concatenations: usize,
    },
    Allocation {
        kind: AllocationKind,
        ty: Type,
        outcome: AllocationOutcome,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InlineOutcome {
    Inlined,
    InlineHint,
    ClassFields,
    KnownClosure,
    ClosurePair,
    Required,
    Profitability,
    CallerGrowth,
    IndirectCall,
    NoBody,
    UnsupportedBody,
    RecursiveCallee,
    ProtocolCallee,
    RecursiveExpansion,
    Depth,
    GrowthExhausted,
    ReleasePublication,
}

#[derive(Debug)]
pub struct InlineEstimate {
    pub inline_hint: bool,
    pub original_execution: usize,
    pub original_size: usize,
    pub baseline_execution: usize,
    pub baseline_size: usize,
    pub ordinary: InlineCost,
    pub projection: InlineProjection,
    pub callback_pair: Option<CallbackPairEstimate>,
    pub remaining_growth: usize,
    pub region_remaining_growth: usize,
    pub caller_remaining_growth: usize,
    pub in_loop: bool,
    pub heat: InlineHeat,
    pub caller_size: usize,
    pub constant_arguments: usize,
    pub exact_arguments: usize,
    pub result_used: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct CallbackPairEstimate {
    pub cost: InlineCost,
    pub region_growth: usize,
    pub invokes: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct InlineHeat {
    pub source: InlineHeatSource,
    pub loop_depth: usize,
    pub loop_header: Option<BlockId>,
    pub numerator: u64,
    pub denominator: u64,
    pub profile: Option<ProfileHeat>,
    pub sample: Option<(scoop_profile::Location, scoop_profile::SampleWeight)>,
}

#[derive(Clone, Copy, Debug)]
pub struct ProfileHeat {
    pub location: Option<scoop_profile::Location>,
    pub count: scoop_profile::Count,
    pub global: Option<scoop_profile::HeatClass>,
    pub frequency: Result<scoop_profile::Frequency, scoop_profile::MissingCount>,
}

#[derive(Clone, Copy, Debug)]
pub enum InlineHeatSource {
    Ordinary,
    Loop,
    ColdExit,
    Profile,
    Sample,
}

#[derive(Clone, Copy, Debug)]
pub struct InlineBenefit {
    pub call: usize,
    pub loop_dispatch: usize,
    pub abi: usize,
    pub simplification: usize,
    pub projection: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct InlineCost {
    pub execution: usize,
    pub size: usize,
    pub net_growth: usize,
    pub growth: usize,
    pub complexity: usize,
    pub benefit: InlineBenefit,
    pub weighted_benefit: usize,
    pub penalty: usize,
}

#[derive(Debug)]
pub enum InlineProjection {
    NotAttempted,
    Unproven,
    Estimated(InlineCost),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AllocationKind {
    Box,
    Closure,
    Class,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AllocationOutcome {
    Eliminated,
    MaterializedOnEscape,
    ReleaseHook,
    Representation,
    AmbiguousSource,
    LoopCarried,
    NotDominating,
    UnreplacedUses { reads: usize, replacements: usize },
}

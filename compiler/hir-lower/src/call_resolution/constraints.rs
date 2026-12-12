//! Candidate-local inference identities and declarative constraints.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use scoop_hir as hir;

use super::arguments::SourceInputId;

static NEXT_SESSION: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct InferenceSessionId(u64);

impl InferenceSessionId {
    fn fresh() -> Self {
        Self(NEXT_SESSION.fetch_add(1, Ordering::Relaxed))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct OwnerInferenceVariableId {
    session: InferenceSessionId,
    slot: usize,
    index: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct CallableInferenceVariableId {
    session: InferenceSessionId,
    slot: usize,
    index: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum InferenceVariableId {
    Owner(OwnerInferenceVariableId),
    Callable(CallableInferenceVariableId),
}

impl InferenceVariableId {
    const fn slot(self) -> usize {
        match self {
            Self::Owner(variable) => variable.slot,
            Self::Callable(variable) => variable.slot,
        }
    }

    pub(crate) const fn group_index(self) -> usize {
        match self {
            Self::Owner(variable) => variable.index,
            Self::Callable(variable) => variable.index,
        }
    }
}

impl From<OwnerInferenceVariableId> for InferenceVariableId {
    fn from(value: OwnerInferenceVariableId) -> Self {
        Self::Owner(value)
    }
}

impl From<CallableInferenceVariableId> for InferenceVariableId {
    fn from(value: CallableInferenceVariableId) -> Self {
        Self::Callable(value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TypeTerm {
    /// A declaration template. Every `Type::Param` reached through this term
    /// must belong to the current inference session and becomes a variable.
    Type(hir::TypeId),
    /// A type synthesized in the surrounding semantic context. Its type
    /// parameters are rigid inputs, even when nested in an application.
    Rigid(hir::TypeId),
    Variable(InferenceVariableId),
}

impl From<hir::TypeId> for TypeTerm {
    fn from(value: hir::TypeId) -> Self {
        Self::Rigid(value)
    }
}

impl From<InferenceVariableId> for TypeTerm {
    fn from(value: InferenceVariableId) -> Self {
        Self::Variable(value)
    }
}

impl From<OwnerInferenceVariableId> for TypeTerm {
    fn from(value: OwnerInferenceVariableId) -> Self {
        Self::Variable(value.into())
    }
}

impl From<CallableInferenceVariableId> for TypeTerm {
    fn from(value: CallableInferenceVariableId) -> Self {
        Self::Variable(value.into())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CallableParameter {
    Contextual,
    Explicit(TypeTerm),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CallableReturn {
    Contextual,
    Explicit(TypeTerm),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CallableShape {
    pub(crate) category: CallableCategory,
    pub(crate) is_suspend: bool,
    pub(crate) parameters: Vec<CallableParameter>,
    pub(crate) return_type: CallableReturn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CallableCategory {
    Managed,
    Native,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NominalApplication {
    pub(crate) template: hir::SourceNominalId,
    pub(crate) arguments: Vec<TypeTerm>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Constraint {
    Equal(TypeTerm, TypeTerm),
    Subtype(TypeTerm, TypeTerm),
    CallableShape(CallableShape, TypeTerm),
    Kind(InferenceVariableId, hir::TypeParamKind),
    ClassBound(InferenceVariableId, TypeTerm),
    Implements(InferenceVariableId, TypeTerm),
    ExcludesInterface(InferenceVariableId, TypeTerm),
    Companion(InferenceVariableId, hir::CompanionBounds),
    MemberRequirement(hir::MemberRequirement),
    ConcreteApplication(NominalApplication),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConstraintOrigin {
    Declaration,
    Receiver,
    Argument(SourceInputId),
    ExplicitTypeArgument(u32),
    ExpectedResult,
    TypeParameterBound(hir::TypeParamId),
    Specificity,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ConstraintRecord {
    pub(crate) constraint: Constraint,
    pub(crate) origin: ConstraintOrigin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RelationKind {
    Equal,
    Subtype,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CallableShapeMismatch {
    ExpectedCallable,
    Suspend,
    Arity { expected: usize, actual: usize },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MemberRequirementFailure {
    pub code: scoop_source::DiagnosticIdentifier,
    pub message: String,
    pub notes: Vec<scoop_source::DiagnosticNote>,
}
impl MemberRequirementFailure {
    pub fn new(code: scoop_source::DiagnosticCode, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            notes: Vec::new(),
        }
    }
}
impl std::fmt::Display for MemberRequirementFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ConstraintFailureKind {
    MemberRequirement(MemberRequirementFailure),
    Companion {
        variable: InferenceVariableId,
        message: String,
    },
    ExcludedInterface {
        variable: InferenceVariableId,
        solution: hir::TypeId,
        required: hir::TypeId,
        outcome: crate::types::InterfaceExclusion,
    },
    Relation {
        relation: RelationKind,
        left: TypeTerm,
        right: TypeTerm,
    },
    CallableShape(CallableShapeMismatch),
    ConflictingExactBounds {
        variable: InferenceVariableId,
        first: hir::TypeId,
        second: hir::TypeId,
    },
    NoUniqueSolution {
        variable: InferenceVariableId,
        lower_bounds: Vec<hir::TypeId>,
        upper_bounds: Vec<hir::TypeId>,
        solution_frontier: Vec<hir::TypeId>,
    },
    Kind {
        variable: InferenceVariableId,
        solution: hir::TypeId,
        required: hir::TypeParamKind,
    },
    InterfaceBound {
        variable: InferenceVariableId,
        solution: hir::TypeId,
        required: hir::TypeId,
    },
    ClassBound {
        variable: InferenceVariableId,
        solution: hir::TypeId,
        required: hir::TypeId,
    },
    UnresolvedTerm(TypeTerm),
    NonConcreteApplication(NominalApplication),
}

impl ConstraintFailureKind {
    pub(crate) fn inference_variable(&self) -> Option<InferenceVariableId> {
        match self {
            Self::Companion { variable, .. }
            | Self::ConflictingExactBounds { variable, .. }
            | Self::NoUniqueSolution { variable, .. }
            | Self::Kind { variable, .. }
            | Self::InterfaceBound { variable, .. }
            | Self::ExcludedInterface { variable, .. }
            | Self::ClassBound { variable, .. } => Some(*variable),
            Self::Relation { left, right, .. } => [left, right].into_iter().find_map(|term| {
                let TypeTerm::Variable(variable) = term else {
                    return None;
                };
                Some(*variable)
            }),
            Self::UnresolvedTerm(TypeTerm::Variable(variable)) => Some(*variable),
            Self::MemberRequirement(_)
            | Self::CallableShape(_)
            | Self::UnresolvedTerm(TypeTerm::Type(_) | TypeTerm::Rigid(_))
            | Self::NonConcreteApplication(_) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ConstraintFailure {
    pub(crate) origin: ConstraintOrigin,
    pub(crate) kind: ConstraintFailureKind,
}

/// An unsatisfied source constraint and a broken inference graph have different
/// consumers. Internal failures must abort candidate selection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum InferenceFailure {
    Constraint(ConstraintFailure),
    Internal(InferenceInvariantError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InferenceInvariantError {
    pub(crate) origin: ConstraintOrigin,
    pub(crate) kind: InferenceInvariantErrorKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum InferenceInvariantErrorKind {
    ForeignVariable(InferenceVariableId),
    ForeignTypeParameter(hir::TypeParamId),
}

impl std::fmt::Display for InferenceInvariantError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.kind {
            InferenceInvariantErrorKind::ForeignVariable(variable) => write!(
                f,
                "inference variable {variable:?} belongs to another session ({:?})",
                self.origin
            ),
            InferenceInvariantErrorKind::ForeignTypeParameter(parameter) => write!(
                f,
                "type parameter {parameter:?} is outside the inference declaration ({:?})",
                self.origin
            ),
        }
    }
}
impl std::error::Error for InferenceInvariantError {}

/// The first two variable groups belong to the selected declaration.
/// Conditional requirements and forwarding captures add private variables
/// after them and never become arguments of the declaration.
#[derive(Debug)]
pub(crate) struct InferenceSession {
    id: InferenceSessionId,
    owner_variables: Vec<OwnerInferenceVariableId>,
    callable_variables: Vec<CallableInferenceVariableId>,
    variables: Vec<InferenceVariableId>,
    by_parameter: HashMap<hir::TypeParamId, InferenceVariableId>,
    constraints: Vec<ConstraintRecord>,
}

impl InferenceSession {
    pub(crate) fn new(
        owner_parameters: &[hir::TypeParamDecl],
        callable_parameters: &[hir::TypeParamDecl],
    ) -> Self {
        let mut session = Self {
            id: InferenceSessionId::fresh(),
            owner_variables: Vec::new(),
            callable_variables: Vec::new(),
            variables: Vec::new(),
            by_parameter: HashMap::new(),
            constraints: Vec::new(),
        };
        session.owner_variables = session.add_owner_parameters(owner_parameters);
        for (index, parameter) in callable_parameters.iter().enumerate() {
            let variable = CallableInferenceVariableId {
                session: session.id,
                slot: session.variables.len(),
                index,
            };
            session.register_parameter(parameter.id, variable.into());
            session.callable_variables.push(variable);
        }
        session
    }

    pub(super) fn add_owner_parameters(
        &mut self,
        parameters: &[hir::TypeParamDecl],
    ) -> Vec<OwnerInferenceVariableId> {
        parameters
            .iter()
            .enumerate()
            .map(|(index, parameter)| {
                let variable = OwnerInferenceVariableId {
                    session: self.id,
                    slot: self.variables.len(),
                    index,
                };
                self.register_parameter(parameter.id, variable.into());
                variable
            })
            .collect()
    }

    fn register_parameter(&mut self, parameter: hir::TypeParamId, variable: InferenceVariableId) {
        assert!(
            self.by_parameter.insert(parameter, variable).is_none(),
            "one declaration type parameter cannot occur twice in an inference session"
        );
        self.variables.push(variable);
    }

    pub(crate) fn owner_variables(&self) -> &[OwnerInferenceVariableId] {
        &self.owner_variables
    }

    pub(crate) fn callable_variables(&self) -> &[CallableInferenceVariableId] {
        &self.callable_variables
    }

    pub(crate) fn variable_for(&self, parameter: hir::TypeParamId) -> Option<InferenceVariableId> {
        self.by_parameter.get(&parameter).copied()
    }

    pub(crate) fn push(&mut self, constraint: Constraint, origin: ConstraintOrigin) {
        self.constraints
            .push(ConstraintRecord { constraint, origin });
    }

    pub(crate) fn variables(&self) -> &[InferenceVariableId] {
        &self.variables
    }

    pub(crate) fn constraints(&self) -> &[ConstraintRecord] {
        &self.constraints
    }

    pub(crate) fn variable_index(&self, variable: InferenceVariableId) -> Option<usize> {
        let slot = variable.slot();
        (self.variables.get(slot) == Some(&variable)).then_some(slot)
    }
}

impl ConstraintFailure {
    pub(crate) fn code(&self) -> scoop_source::DiagnosticIdentifier {
        use scoop_source::DiagnosticCode as Code;
        match &self.kind {
            ConstraintFailureKind::MemberRequirement(failure) => return failure.code.clone(),
            ConstraintFailureKind::Companion { .. } => Code::E0617,
            ConstraintFailureKind::ExcludedInterface { .. } => Code::E0604,
            ConstraintFailureKind::Relation { .. } => Code::E0501,
            ConstraintFailureKind::CallableShape(shape) => match shape {
                CallableShapeMismatch::ExpectedCallable => Code::E0502,
                CallableShapeMismatch::Suspend => Code::E0504,
                CallableShapeMismatch::Arity { .. } => Code::E0503,
            },
            ConstraintFailureKind::ConflictingExactBounds { .. } => Code::E0605,
            ConstraintFailureKind::NoUniqueSolution {
                solution_frontier, ..
            } => {
                if solution_frontier.len() > 1 {
                    Code::E0606
                } else {
                    Code::E0607
                }
            }
            ConstraintFailureKind::Kind { .. } => Code::E0602,
            ConstraintFailureKind::InterfaceBound { .. }
            | ConstraintFailureKind::ClassBound { .. } => Code::E0603,
            ConstraintFailureKind::UnresolvedTerm(_)
            | ConstraintFailureKind::NonConcreteApplication(_) => Code::E0607,
        }
        .into()
    }
}

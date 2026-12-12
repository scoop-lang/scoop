use scoop_identity::{
    CallableMaterialization, CallableMaterializationContext, CallableOdrMemberId, CallableOwner,
    CallableTemplateOwner, CborIdentityRecord, CoreBuiltinNominal, ExactCallableSignature,
    ExactTypeKey, OdrGroupId, OdrMemberDiscriminator, OdrMemberId, OdrMemberIdentityError,
    OdrMemberKey, OdrMemberRole, PersistentCallableApplicationId, PersistentGeneratedCallableId,
    PersistentInitializationUnitId, StrongCallableDefinitionOwner,
};
use scoop_wire::HashError;

use crate::{CallableSignatureRecord, CallableSignatureSubject, FunctionId};

pub type SourceCallableOdrMemberRecord = CborIdentityRecord<OdrMemberId, OdrMemberKey>;

#[derive(Clone, Debug, Eq, PartialEq)]
enum SourceCallableOwner {
    Lexical(Option<SourceCallableOdrMemberRecord>),
    Exact(crate::ExactOwnerRoot),
}

/// One callable materialization from LocalConcrete HIR at its MIR function
/// location.
///
/// The identity remains HIR-owned. MIR retains this typed relation so later
/// transforms can identify source callables without recovering them from
/// display names, symbols, or arena ordinals.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceCallableMaterialization {
    function: FunctionId,
    materialization: CallableMaterialization,
    owner: SourceCallableOwner,
    signature: CallableSignatureRecord,
}

impl SourceCallableMaterialization {
    pub fn strong(
        function: FunctionId,
        owner: StrongCallableDefinitionOwner,
        signature: ExactCallableSignature,
    ) -> Self {
        use StrongCallableDefinitionOwner as Strong;
        let template = match owner {
            Strong::Function(id) => CallableTemplateOwner::Function(id),
            Strong::Constructor(id) => CallableTemplateOwner::Constructor(id),
            Strong::PropertyAccessor(id) => CallableTemplateOwner::Accessor(id),
            Strong::GeneratedCallable(id) => CallableTemplateOwner::Generated(id),
        };
        Self {
            function,
            materialization: CallableMaterialization::new(
                template,
                CallableMaterializationContext::NoSubstitution,
            ),
            owner: SourceCallableOwner::Lexical(None),
            signature: CallableSignatureRecord::new(
                CallableSignatureSubject::strong(owner.callable_owner()),
                signature,
            ),
        }
    }

    pub fn application(
        function: FunctionId,
        template: CallableTemplateOwner,
        application: PersistentCallableApplicationId,
        group: OdrGroupId,
        signature: ExactCallableSignature,
    ) -> Result<Self, SourceCallableMaterializationError> {
        let discriminator = match template {
            CallableTemplateOwner::Generated(id) => OdrMemberDiscriminator::GeneratedCallable(id),
            _ => OdrMemberDiscriminator::CallableApplication(application),
        };
        Self::odr(
            function,
            CallableMaterialization::new(
                template,
                CallableMaterializationContext::Application(application),
            ),
            callable_member(group, discriminator)?,
            signature,
        )
    }

    pub fn initialization_application(
        function: FunctionId,
        generated: PersistentGeneratedCallableId,
        unit: PersistentInitializationUnitId,
        group: OdrGroupId,
        signature: ExactCallableSignature,
    ) -> Result<Self, SourceCallableMaterializationError> {
        Self::odr(
            function,
            CallableMaterialization::new(
                CallableTemplateOwner::Generated(generated),
                CallableMaterializationContext::InitializationApplication(unit),
            ),
            callable_member(group, OdrMemberDiscriminator::GeneratedCallable(generated))?,
            signature,
        )
    }

    fn odr(
        function: FunctionId,
        materialization: CallableMaterialization,
        member: SourceCallableOdrMemberRecord,
        signature: ExactCallableSignature,
    ) -> Result<Self, SourceCallableMaterializationError> {
        let subject = CallableSignatureSubject::odr(
            CallableOdrMemberId::from_key(member.key())
                .map_err(SourceCallableMaterializationError::OdrMember)?,
        );
        Ok(Self {
            function,
            materialization,
            owner: SourceCallableOwner::Lexical(Some(member)),
            signature: CallableSignatureRecord::new(subject, signature),
        })
    }

    pub fn derived_equality(
        function: FunctionId,
        exact: &crate::SourceExactTypeRecord,
        nominal_group: Option<&crate::SourceNominalSpecializationRecord>,
        signature: ExactCallableSignature,
    ) -> Result<Self, SourceCallableMaterializationError> {
        let generated = scoop_identity::PersistentGeneratedCallableId::from_key(
            &scoop_identity::GeneratedCallableKey::DerivedEquality {
                exact_owner: exact.id(),
            },
        )
        .map_err(SourceCallableMaterializationError::GeneratedCallable)?;
        Self::exact_method(function, exact, nominal_group, signature, generated)
    }

    fn exact_method(
        function: FunctionId,
        exact: &crate::SourceExactTypeRecord,
        nominal_group: Option<&crate::SourceNominalSpecializationRecord>,
        signature: ExactCallableSignature,
        generated: scoop_identity::PersistentGeneratedCallableId,
    ) -> Result<Self, SourceCallableMaterializationError> {
        let discriminator = OdrMemberDiscriminator::GeneratedCallable(generated);
        let owner = if matches!(exact.key(), ExactTypeKey::Nominal(owner)
            if *owner == CoreBuiltinNominal::Unit.identity_record().id())
        {
            if nominal_group.is_some() {
                return Err(SourceCallableMaterializationError::ExactOwner(
                    crate::ExactOwnerRootError::UnexpectedNominalGroup,
                ));
            }
            // Unit has no source equality body owned by a defining Cone.
            crate::ExactOwnerRoot::structural(exact, OdrMemberRole::CallableBody, discriminator)
        } else {
            crate::ExactOwnerRoot::for_member(
                exact,
                nominal_group,
                OdrMemberRole::CallableBody,
                discriminator,
            )
        }
        .map_err(SourceCallableMaterializationError::ExactOwner)?;
        let subject = match owner.member_record() {
            Some(member) => CallableSignatureSubject::odr(
                CallableOdrMemberId::from_key(member.key())
                    .map_err(SourceCallableMaterializationError::OdrMember)?,
            ),
            None => CallableSignatureSubject::strong(CallableOwner::Generated(generated)),
        };
        Ok(Self {
            function,
            materialization: CallableMaterialization::new(
                CallableTemplateOwner::Generated(generated),
                CallableMaterializationContext::NoSubstitution,
            ),
            owner: SourceCallableOwner::Exact(owner),
            signature: CallableSignatureRecord::new(subject, signature),
        })
    }

    pub const fn function(&self) -> FunctionId {
        self.function
    }

    pub const fn materialization(&self) -> CallableMaterialization {
        self.materialization
    }

    pub const fn odr_member_record(&self) -> Option<&SourceCallableOdrMemberRecord> {
        match &self.owner {
            SourceCallableOwner::Lexical(member) => member.as_ref(),
            SourceCallableOwner::Exact(owner) => owner.member_record(),
        }
    }

    pub const fn exact_owner(&self) -> Option<&crate::ExactOwnerRoot> {
        match &self.owner {
            SourceCallableOwner::Lexical(_) => None,
            SourceCallableOwner::Exact(owner) => Some(owner),
        }
    }

    pub const fn signature_record(&self) -> &CallableSignatureRecord {
        &self.signature
    }

    fn sort_key(&self) -> u32 {
        self.function.into_raw().into_u32()
    }
}

fn callable_member(
    group: OdrGroupId,
    discriminator: OdrMemberDiscriminator,
) -> Result<SourceCallableOdrMemberRecord, SourceCallableMaterializationError> {
    let key = OdrMemberKey::new(group, OdrMemberRole::CallableBody, discriminator)
        .map_err(SourceCallableMaterializationError::OdrMember)?;
    CborIdentityRecord::from_key(key).map_err(SourceCallableMaterializationError::OdrMemberRecord)
}

/// Complete one-to-one relation for LocalConcrete HIR callables transposed
/// into this MIR module.
///
/// MIR-generated functions do not enter this relation. They retain their own
/// generated callable identities in the metadata owned by their transform.
#[derive(Clone, Debug, Default)]
pub struct SourceCallableMaterializations {
    entries: Vec<SourceCallableMaterialization>,
    by_materialization: Vec<usize>,
}

impl SourceCallableMaterializations {
    pub fn checked(
        mut entries: Vec<SourceCallableMaterialization>,
    ) -> Result<Self, SourceCallableMaterializationRelationError> {
        entries.sort_by_key(SourceCallableMaterialization::sort_key);
        if let Some((first, _)) = entries
            .windows(2)
            .enumerate()
            .find(|(_, pair)| pair[0].function == pair[1].function)
        {
            return Err(
                SourceCallableMaterializationRelationError::DuplicateFunction {
                    first,
                    index: first + 1,
                },
            );
        }
        let mut by_materialization = std::collections::BTreeMap::new();
        let mut by_subject = std::collections::HashMap::new();
        for (index, entry) in entries.iter().enumerate() {
            if let Some(&first) = by_materialization.get(&entry.materialization) {
                return Err(
                    SourceCallableMaterializationRelationError::DuplicateMaterialization {
                        first,
                        index,
                    },
                );
            }
            if let Some(&first) = by_subject.get(&entry.signature.subject()) {
                return Err(
                    SourceCallableMaterializationRelationError::DuplicateSignatureSubject {
                        first,
                        index,
                    },
                );
            }
            by_materialization.insert(entry.materialization, index);
            by_subject.insert(entry.signature.subject(), index);
        }
        Ok(Self {
            entries,
            by_materialization: by_materialization.into_values().collect(),
        })
    }

    pub fn get(&self, function: FunctionId) -> Option<&SourceCallableMaterialization> {
        let key = function.into_raw().into_u32();
        self.entries
            .binary_search_by_key(&key, SourceCallableMaterialization::sort_key)
            .ok()
            .map(|index| &self.entries[index])
    }

    pub fn get_by_materialization(
        &self,
        materialization: CallableMaterialization,
    ) -> Option<&SourceCallableMaterialization> {
        self.by_materialization
            .binary_search_by_key(&materialization, |&index| {
                self.entries[index].materialization
            })
            .ok()
            .map(|index| &self.entries[self.by_materialization[index]])
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &SourceCallableMaterialization> {
        self.entries.iter()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SourceCallableMaterializationRelationError {
    DuplicateFunction { first: usize, index: usize },
    DuplicateMaterialization { first: usize, index: usize },
    DuplicateSignatureSubject { first: usize, index: usize },
}

impl std::fmt::Display for SourceCallableMaterializationRelationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DuplicateFunction { first, index } => write!(
                formatter,
                "source callable entries {first} and {index} have the same MIR function"
            ),
            Self::DuplicateMaterialization { first, index } => write!(
                formatter,
                "source callable entries {first} and {index} have the same materialization"
            ),
            Self::DuplicateSignatureSubject { first, index } => write!(
                formatter,
                "source callable entries {first} and {index} have the same signature subject"
            ),
        }
    }
}

impl std::error::Error for SourceCallableMaterializationRelationError {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SourceCallableMaterializationError {
    OdrMember(OdrMemberIdentityError),
    OdrMemberRecord(HashError),
    GeneratedCallable(scoop_identity::GeneratedCallableIdentityError),
    ExactOwner(crate::ExactOwnerRootError),
}

impl std::fmt::Display for SourceCallableMaterializationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OdrMember(error) => write!(formatter, "invalid callable ODR member: {error}"),
            Self::OdrMemberRecord(error) => {
                write!(
                    formatter,
                    "cannot derive callable ODR member identity: {error}"
                )
            }
            Self::GeneratedCallable(error) => {
                write!(formatter, "cannot derive equality identity: {error}")
            }
            Self::ExactOwner(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for SourceCallableMaterializationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::OdrMember(e) => Some(e),
            Self::OdrMemberRecord(e) => Some(e),
            Self::GeneratedCallable(e) => Some(e),
            Self::ExactOwner(e) => Some(e),
        }
    }
}

#[cfg(test)]
mod tests;

use scoop_identity::{
    CborIdentityRecord, ConeIdentity, ExactTypeKey, OdrGroupId, PersistentExactTypeId,
    SpecializationKey,
};

use crate::Type;

pub type SourceExactTypeRecord = CborIdentityRecord<PersistentExactTypeId, ExactTypeKey>;
pub type SourceNominalSpecializationRecord = CborIdentityRecord<OdrGroupId, SpecializationKey>;

/// The canonical materialization root class of a source exact type.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SourceExactTypeOwner {
    Cone(ConeIdentity),
    NominalApplication(OdrGroupId),
    Structural,
}

/// Complete provenance for an exact source type. A nominal provider and an
/// application specialization cannot be omitted or confused with each other.
#[derive(Clone, Debug)]
pub enum SourceExactTypeOrigin {
    Nominal(ConeIdentity),
    NominalApplication(SourceNominalSpecializationRecord),
    Structural,
}

/// One exact LocalConcrete HIR type after structural transposition into MIR.
/// Its HIR-owned identity and materialization provenance travel together.
#[derive(Clone, Debug)]
pub struct SourceExactTypeIdentity {
    ty: Type,
    identity: SourceExactTypeRecord,
    origin: SourceExactTypeOrigin,
}

impl SourceExactTypeIdentity {
    pub fn checked(
        ty: Type,
        identity: SourceExactTypeRecord,
        origin: SourceExactTypeOrigin,
    ) -> Result<Self, SourceExactTypeIdentityError> {
        match (identity.key(), &origin) {
            (ExactTypeKey::Nominal(_), SourceExactTypeOrigin::Nominal(_)) => {}
            (
                ExactTypeKey::NominalApplication { origin, arguments },
                SourceExactTypeOrigin::NominalApplication(specialization),
            ) => {
                if specialization.key()
                    != &(SpecializationKey::Nominal {
                        origin: *origin,
                        arguments: arguments.clone(),
                    })
                {
                    return Err(SourceExactTypeIdentityError::InvalidNominalSpecialization);
                }
            }
            (
                ExactTypeKey::Tuple(_)
                | ExactTypeKey::Function { .. }
                | ExactTypeKey::RawPointer(_)
                | ExactTypeKey::NativeFunctionPointer { .. }
                | ExactTypeKey::GcLeafNativeFunctionPointer { .. },
                SourceExactTypeOrigin::Structural,
            ) => {}
            _ => return Err(SourceExactTypeIdentityError::OriginKindMismatch),
        }
        Ok(Self {
            ty,
            identity,
            origin,
        })
    }

    pub const fn ty(&self) -> &Type {
        &self.ty
    }

    pub const fn identity_record(&self) -> &SourceExactTypeRecord {
        &self.identity
    }

    pub const fn nominal_specialization(&self) -> Option<&SourceNominalSpecializationRecord> {
        match &self.origin {
            SourceExactTypeOrigin::NominalApplication(record) => Some(record),
            SourceExactTypeOrigin::Nominal(_) | SourceExactTypeOrigin::Structural => None,
        }
    }

    pub const fn owner(&self) -> SourceExactTypeOwner {
        match &self.origin {
            SourceExactTypeOrigin::Nominal(provider) => SourceExactTypeOwner::Cone(*provider),
            SourceExactTypeOrigin::NominalApplication(record) => {
                SourceExactTypeOwner::NominalApplication(record.id())
            }
            SourceExactTypeOrigin::Structural => SourceExactTypeOwner::Structural,
        }
    }
}

/// Complete one-to-one relation for LocalConcrete HIR exact types that occur
/// in this MIR module.
#[derive(Clone, Debug, Default)]
pub struct SourceExactTypeIdentities {
    entries: Vec<SourceExactTypeIdentity>,
    /// Types added after HIR lowering need their exact records in the MIR delta.
    source_len: usize,
    by_type: Vec<usize>,
    by_identity: Vec<usize>,
}

impl SourceExactTypeIdentities {
    pub fn checked(
        entries: Vec<SourceExactTypeIdentity>,
    ) -> Result<Self, SourceExactTypeRelationError> {
        let mut by_type = std::collections::BTreeMap::new();
        let mut by_identity = std::collections::BTreeMap::new();
        for (index, entry) in entries.iter().enumerate() {
            if let Some(&first) = by_type.get(entry.ty()) {
                return Err(SourceExactTypeRelationError::DuplicateType { first, index });
            }
            if let Some(&first) = by_identity.get(&entry.identity.id()) {
                return Err(SourceExactTypeRelationError::DuplicateIdentity { first, index });
            }
            by_type.insert(entry.ty(), index);
            by_identity.insert(entry.identity.id(), index);
        }
        let by_type = by_type.into_values().collect();
        let by_identity = by_identity.into_values().collect();
        Ok(Self {
            source_len: entries.len(),
            entries,
            by_type,
            by_identity,
        })
    }

    pub fn get(&self, ty: &Type) -> Option<&SourceExactTypeIdentity> {
        self.by_type
            .binary_search_by(|&index| self.entries[index].ty().cmp(ty))
            .ok()
            .map(|index| &self.entries[self.by_type[index]])
    }

    pub fn insert_synthesized(
        &mut self,
        entry: SourceExactTypeIdentity,
    ) -> Result<(), SourceExactTypeRelationError> {
        let index = self.entries.len();
        let type_position = match self
            .by_type
            .binary_search_by(|&i| self.entries[i].ty().cmp(entry.ty()))
        {
            Ok(found) => {
                return Err(SourceExactTypeRelationError::DuplicateType {
                    first: self.by_type[found],
                    index,
                });
            }
            Err(position) => position,
        };
        let identity = entry.identity_record().id();
        let id_position = match self
            .by_identity
            .binary_search_by_key(&identity, |&i| self.entries[i].identity_record().id())
        {
            Ok(found) => {
                return Err(SourceExactTypeRelationError::DuplicateIdentity {
                    first: self.by_identity[found],
                    index,
                });
            }
            Err(position) => position,
        };
        self.by_type.insert(type_position, index);
        self.by_identity.insert(id_position, index);
        self.entries.push(entry);
        Ok(())
    }

    pub fn synthesized_records(&self) -> impl ExactSizeIterator<Item = &SourceExactTypeRecord> {
        self.entries[self.source_len..]
            .iter()
            .map(|entry| entry.identity_record())
    }

    pub fn get_by_identity(
        &self,
        identity: PersistentExactTypeId,
    ) -> Option<&SourceExactTypeIdentity> {
        self.by_identity
            .binary_search_by_key(&identity, |&index| {
                self.entries[index].identity_record().id()
            })
            .ok()
            .map(|index| &self.entries[self.by_identity[index]])
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &SourceExactTypeIdentity> {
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
pub enum SourceExactTypeIdentityError {
    OriginKindMismatch,
    InvalidNominalSpecialization,
}

impl std::fmt::Display for SourceExactTypeIdentityError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OriginKindMismatch => {
                formatter.write_str("source exact provenance does not match its identity kind")
            }
            Self::InvalidNominalSpecialization => formatter.write_str(
                "nominal specialization group does not match the exact type application",
            ),
        }
    }
}

impl std::error::Error for SourceExactTypeIdentityError {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SourceExactTypeRelationError {
    DuplicateType { first: usize, index: usize },
    DuplicateIdentity { first: usize, index: usize },
}

impl std::fmt::Display for SourceExactTypeRelationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DuplicateType { first, index } => write!(
                formatter,
                "source exact type entries {first} and {index} have the same MIR type"
            ),
            Self::DuplicateIdentity { first, index } => write!(
                formatter,
                "source exact type entries {first} and {index} have the same persistent identity"
            ),
        }
    }
}

impl std::error::Error for SourceExactTypeRelationError {}

#[cfg(test)]
mod tests;

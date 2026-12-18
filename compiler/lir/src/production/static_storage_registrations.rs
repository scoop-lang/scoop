//! Complete semantic plans for strong static-storage registrations.

use std::collections::BTreeMap;
use std::fmt;

mod initial_values;
use initial_values::StaticInitialStateEncoder;

use scoop_identity::{
    ConeIdentity, LinkageClass, PersistentImmortalObjectId, PersistentLayoutId,
    PersistentSymbolRequest, RepresentationRole, ScanRole,
};
pub use scoop_identity::{PersistentScanId, PersistentStaticStorageId};

use crate::{
    EnumRepr, GlobalInit, LirConstantImage, LirStaticInitialState, LirTargetProfile, LirType,
    PointerKind, RefScan, StaticStorageLayout,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StaticStorageScanKindV1 {
    None,
    Recursive,
}

impl StaticStorageScanKindV1 {
    pub const fn tag(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Recursive => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct StaticImmortalRelocationPlanV1 {
    pointer_offset: u64,
    target: PersistentImmortalObjectId,
}

impl StaticImmortalRelocationPlanV1 {
    pub(crate) const fn from_artifact(
        pointer_offset: u64,
        target: PersistentImmortalObjectId,
    ) -> Self {
        Self {
            pointer_offset,
            target,
        }
    }

    pub const fn pointer_offset(self) -> u64 {
        self.pointer_offset
    }

    pub const fn target(self) -> PersistentImmortalObjectId {
        self.target
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StrongStaticStorageInitialStatePlanV1 {
    ZeroedForRuntimeUnit,
    EncodedStaticValue {
        initial_template: Vec<u8>,
        immortal_relocations: Vec<StaticImmortalRelocationPlanV1>,
    },
}

impl StrongStaticStorageInitialStatePlanV1 {
    pub const fn tag(&self) -> u32 {
        match self {
            Self::ZeroedForRuntimeUnit => 1,
            Self::EncodedStaticValue { .. } => 2,
        }
    }

    pub fn immortal_relocations(&self) -> &[StaticImmortalRelocationPlanV1] {
        match self {
            Self::ZeroedForRuntimeUnit => &[],
            Self::EncodedStaticValue {
                immortal_relocations,
                ..
            } => immortal_relocations,
        }
    }

    pub fn initial_template(&self) -> &[u8] {
        match self {
            Self::ZeroedForRuntimeUnit => &[],
            Self::EncodedStaticValue {
                initial_template, ..
            } => initial_template,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StrongStaticStorageSemanticPlanV1 {
    storage: PersistentStaticStorageId,
    symbol: PersistentSymbolRequest,
    layout: StaticStorageLayout,
    layout_provider: ConeIdentity,
    scan_program: RefScan,
    scan_kind: StaticStorageScanKindV1,
    byte_size: u64,
    allocation_extent: u64,
    required_alignment: u64,
    initial_state: StrongStaticStorageInitialStatePlanV1,
}

impl StrongStaticStorageSemanticPlanV1 {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_artifact(
        storage: PersistentStaticStorageId,
        symbol: PersistentSymbolRequest,
        layout: StaticStorageLayout,
        layout_provider: ConeIdentity,
        scan_program: RefScan,
        scan_kind: StaticStorageScanKindV1,
        byte_size: u64,
        allocation_extent: u64,
        required_alignment: u64,
        initial_state: StrongStaticStorageInitialStatePlanV1,
    ) -> Self {
        Self {
            storage,
            symbol,
            layout,
            layout_provider,
            scan_program,
            scan_kind,
            byte_size,
            allocation_extent,
            required_alignment,
            initial_state,
        }
    }

    pub const fn storage(&self) -> PersistentStaticStorageId {
        self.storage
    }

    pub const fn symbol(&self) -> PersistentSymbolRequest {
        self.symbol
    }

    pub fn layout(&self) -> PersistentLayoutId {
        self.layout.layout()
    }

    pub fn scan(&self) -> PersistentScanId {
        self.layout.scan()
    }

    pub const fn layout_provider(&self) -> ConeIdentity {
        self.layout_provider
    }

    pub const fn value_layout(&self) -> &StaticStorageLayout {
        &self.layout
    }

    pub const fn scan_program(&self) -> &RefScan {
        &self.scan_program
    }

    pub const fn scan_kind(&self) -> StaticStorageScanKindV1 {
        self.scan_kind
    }

    pub const fn byte_size(&self) -> u64 {
        self.byte_size
    }

    pub const fn allocation_extent(&self) -> u64 {
        self.allocation_extent
    }

    pub const fn required_alignment(&self) -> u64 {
        self.required_alignment
    }

    pub const fn initial_state(&self) -> &StrongStaticStorageInitialStatePlanV1 {
        &self.initial_state
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StrongStaticStorageSemanticPlanSetV1 {
    producer: ConeIdentity,
    storages: Vec<StrongStaticStorageSemanticPlanV1>,
}

impl StrongStaticStorageSemanticPlanSetV1 {
    pub fn from_module(
        module: &crate::Module,
    ) -> Result<Self, StrongStaticStorageSemanticPlanBuildError> {
        Self::from_parts(
            module.cone,
            module.target.meta.target_profile,
            &module.target.globals,
            &module.target.structs,
            &module.target.enums,
        )
    }

    pub(crate) const fn from_artifact(
        producer: ConeIdentity,
        storages: Vec<StrongStaticStorageSemanticPlanV1>,
    ) -> Self {
        Self { producer, storages }
    }

    pub(crate) fn from_parts(
        producer: ConeIdentity,
        target: LirTargetProfile,
        globals: &la_arena::Arena<crate::Global>,
        structs: &crate::StructDefs,
        enums: &crate::EnumDefs,
    ) -> Result<Self, StrongStaticStorageSemanticPlanBuildError> {
        let mut storages = BTreeMap::new();
        for (_, global) in globals.iter() {
            let GlobalInit::Storage {
                identity,
                layout,
                geometry,
                ty,
                initial_state,
            } = &global.init
            else {
                continue;
            };
            let storage = identity.identity_record().id();
            if global.address_kind != PointerKind::Raw {
                return Err(StrongStaticStorageSemanticPlanBuildError::AddressKind {
                    storage,
                    actual: global.address_kind,
                });
            }
            if !matches!(
                identity.symbol_request().linkage(),
                LinkageClass::ConeStrong | LinkageClass::OdrWeak
            ) {
                return Err(StrongStaticStorageSemanticPlanBuildError::Linkage {
                    storage,
                    actual: identity.symbol_request().linkage(),
                });
            }
            let layout_key = layout.layout_key();
            if layout_key.target_profile() != &target.wire_id()
                || geometry.data_layout() != target.data_layout()
            {
                return Err(StrongStaticStorageSemanticPlanBuildError::LayoutTarget { storage });
            }
            if layout_key.representation() == RepresentationRole::ManagedObject {
                return Err(
                    StrongStaticStorageSemanticPlanBuildError::LayoutRepresentation {
                        storage,
                        actual: layout_key.representation(),
                    },
                );
            }
            if let StaticStorageLayout::Local(identity) = layout
                && (identity.scan_record().key().layout() != layout.layout()
                    || identity.scan_record().key().role() != ScanRole::InlineValue)
            {
                return Err(StrongStaticStorageSemanticPlanBuildError::ScanIdentity { storage });
            }
            // A valid byte extent does not make an internal SSA domain legal
            // as a global. Keep this type check independent of placement.
            if let Some(kind) = invalid_storage_type(ty, structs, enums) {
                return Err(StrongStaticStorageSemanticPlanBuildError::Shape { storage, kind });
            }
            let byte_size = geometry.size();
            let required_alignment = geometry.alignment().get();
            let allocation_extent = byte_size.max(1);
            if !layout.matches_value(byte_size, required_alignment, &global.scan) {
                return Err(
                    StrongStaticStorageSemanticPlanBuildError::DependencyLayout { storage },
                );
            }
            validate_static_scan(storage, target, byte_size, &global.scan)?;
            let scan_kind = if global.scan.contains_reference() {
                StaticStorageScanKindV1::Recursive
            } else if global.scan == RefScan::None {
                StaticStorageScanKindV1::None
            } else {
                return Err(
                    StrongStaticStorageSemanticPlanBuildError::NonCanonicalEmptyScan(storage),
                );
            };
            let initial_state = match initial_state {
                LirStaticInitialState::ZeroedForRuntimeUnit => {
                    StrongStaticStorageInitialStatePlanV1::ZeroedForRuntimeUnit
                }
                LirStaticInitialState::EncodedStaticValue { payload } => {
                    let template_length = usize::try_from(allocation_extent).map_err(|_| {
                        StrongStaticStorageSemanticPlanBuildError::TemplateExtent {
                            storage,
                            allocation_extent,
                        }
                    })?;
                    let mut initial_template = Vec::new();
                    initial_template
                        .try_reserve_exact(template_length)
                        .map_err(
                            |_| StrongStaticStorageSemanticPlanBuildError::TemplateExtent {
                                storage,
                                allocation_extent,
                            },
                        )?;
                    initial_template.resize(template_length, 0);
                    let mut immortal_relocations = Vec::new();
                    StaticInitialStateEncoder {
                        target,
                        globals,
                        structs,
                        enums,
                        storage,
                        template: &mut initial_template,
                        relocations: &mut immortal_relocations,
                    }
                    .collect(ty, payload, 0)?;
                    immortal_relocations.sort_unstable();
                    if let Some(pair) = immortal_relocations
                        .windows(2)
                        .find(|pair| pair[0].pointer_offset == pair[1].pointer_offset)
                    {
                        return Err(
                            StrongStaticStorageSemanticPlanBuildError::DuplicateRelocation {
                                storage,
                                offset: pair[0].pointer_offset,
                            },
                        );
                    }
                    StrongStaticStorageInitialStatePlanV1::EncodedStaticValue {
                        initial_template,
                        immortal_relocations,
                    }
                }
            };
            let plan = StrongStaticStorageSemanticPlanV1 {
                storage,
                symbol: identity.symbol_request(),
                layout: layout.clone(),
                layout_provider: layout.provider(producer),
                scan_program: global.scan.clone(),
                scan_kind,
                byte_size,
                allocation_extent,
                required_alignment,
                initial_state,
            };
            if storages.insert(storage, plan).is_some() {
                return Err(StrongStaticStorageSemanticPlanBuildError::DuplicateStorage(
                    storage,
                ));
            }
        }
        Ok(Self {
            producer,
            storages: storages.into_values().collect(),
        })
    }

    pub const fn producer(&self) -> ConeIdentity {
        self.producer
    }

    pub fn storages(&self) -> &[StrongStaticStorageSemanticPlanV1] {
        &self.storages
    }
}

fn invalid_storage_type(
    ty: &LirType,
    structs: &crate::StructDefs,
    enums: &crate::EnumDefs,
) -> Option<crate::TypeInstanceShapeError> {
    use crate::TypeInstanceShapeError as E;
    match ty {
        LirType::MachineScalar(_) => Some(E::MachineScalar),
        LirType::Void
        | LirType::ExceptionRecord
        | LirType::EngineRef(_)
        | LirType::WasmRecord(_) => Some(E::NonNativeStorage),
        LirType::Aggregate(fields) => fields
            .iter()
            .find_map(|ty| invalid_storage_type(ty, structs, enums)),
        LirType::Struct(id) if id.into_raw().into_u32() as usize >= structs.len() => {
            Some(E::UnknownStruct)
        }
        LirType::Enum(id) if id.into_raw().into_u32() as usize >= enums.len() => {
            Some(E::UnknownEnum)
        }
        _ => None,
    }
}

fn validate_static_scan(
    storage: PersistentStaticStorageId,
    target: LirTargetProfile,
    byte_size: u64,
    scan: &RefScan,
) -> Result<(), StrongStaticStorageSemanticPlanBuildError> {
    let RefScan::References(offsets) = scan else {
        return if scan == &RefScan::None {
            Ok(())
        } else {
            Err(StrongStaticStorageSemanticPlanBuildError::NonCanonicalRecursiveScan(storage))
        };
    };
    if offsets.is_empty() || offsets.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(StrongStaticStorageSemanticPlanBuildError::NonCanonicalRecursiveScan(storage));
    }
    let pointer = target.pointer_layout(PointerKind::Managed);
    for offset in offsets {
        let end = offset.checked_add(pointer.size_bytes()).ok_or(
            StrongStaticStorageSemanticPlanBuildError::InvalidScanSlot {
                storage,
                offset: *offset,
                byte_size,
            },
        )?;
        if offset % pointer.alignment_bytes() != 0 || end > byte_size {
            return Err(StrongStaticStorageSemanticPlanBuildError::InvalidScanSlot {
                storage,
                offset: *offset,
                byte_size,
            });
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StaticStorageInitialValueFailureV1 {
    TypeMismatch,
    MissingGlobal,
    NonImmortalTarget,
    TargetAddressKind,
    InvalidEnumVariant,
    EnumFieldCount,
    UnknownStruct,
    StructFieldCount,
    AggregateFieldCount,
    OffsetOverflow,
    TemplateBounds,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StrongStaticStorageSemanticPlanBuildError {
    DuplicateStorage(PersistentStaticStorageId),
    AddressKind {
        storage: PersistentStaticStorageId,
        actual: PointerKind,
    },
    Linkage {
        storage: PersistentStaticStorageId,
        actual: LinkageClass,
    },
    DependencyLayout {
        storage: PersistentStaticStorageId,
    },
    LayoutTarget {
        storage: PersistentStaticStorageId,
    },
    LayoutRepresentation {
        storage: PersistentStaticStorageId,
        actual: RepresentationRole,
    },
    ScanIdentity {
        storage: PersistentStaticStorageId,
    },
    NonCanonicalEmptyScan(PersistentStaticStorageId),
    NonCanonicalRecursiveScan(PersistentStaticStorageId),
    InvalidScanSlot {
        storage: PersistentStaticStorageId,
        offset: u64,
        byte_size: u64,
    },
    Shape {
        storage: PersistentStaticStorageId,
        kind: crate::TypeInstanceShapeError,
    },
    InitialValue {
        storage: PersistentStaticStorageId,
        kind: StaticStorageInitialValueFailureV1,
    },
    DuplicateRelocation {
        storage: PersistentStaticStorageId,
        offset: u64,
    },
    TemplateExtent {
        storage: PersistentStaticStorageId,
        allocation_extent: u64,
    },
}

impl fmt::Display for StrongStaticStorageSemanticPlanBuildError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "invalid strong static-storage semantics: {self:?}"
        )
    }
}

impl std::error::Error for StrongStaticStorageSemanticPlanBuildError {}

mod registrations;
pub use registrations::*;

#[cfg(test)]
mod tests;

use scoop_lir::*;

const WORD64: ScalarLayout = ScalarLayout::new(8, 8);
const POINTER64: PointerRepresentation = PointerRepresentation::new(
    WORD64,
    PointerNullEncoding::AllZeroBits,
    InternalPointerCarrier::BitPreservingU64,
);
const SCALARS: [ScalarLayout; 7] = [
    ScalarLayout::new(1, 1),
    ScalarLayout::new(1, 1),
    ScalarLayout::new(2, 2),
    ScalarLayout::new(4, 4),
    ScalarLayout::new(8, 8),
    ScalarLayout::new(4, 4),
    ScalarLayout::new(8, 8),
];

const POINTER32: PointerRepresentation = PointerRepresentation::new(
    ScalarLayout::new(4, 4),
    PointerNullEncoding::AllZeroBits,
    InternalPointerCarrier::BitPreservingU32,
);

pub(crate) const ILP32: TargetDataLayout = TargetDataLayout {
    byte_order: ByteOrder::Little,
    scalar_layouts: SCALARS,
    data_pointer: POINTER32,
    code_pointer: POINTER32,
};

pub(crate) struct LayoutFacts {
    pub data_model: crate::DataModel,
    pub stack_alignment: u64,
    pub llvm_data_layout: &'static str,
    pub object_target: ObjectTargetProfileV1,
    pub architecture: TargetArchitecture,
}

pub(crate) const fn describe(
    triple: &'static str,
    facts: LayoutFacts,
    procedure_abi: ProcedureAbi,
    scoop_abi_classifier: ScoopAbiClassifier,
    exception_model: TargetExceptionModelV1,
) -> TargetLayoutDescription {
    let data_layout = match facts.data_model {
        crate::DataModel::Ilp32 => ILP32,
        crate::DataModel::Lp64 | crate::DataModel::Llp64 => TargetDataLayout {
            byte_order: ByteOrder::Little,
            scalar_layouts: SCALARS,
            data_pointer: POINTER64,
            code_pointer: POINTER64,
        },
    };
    let pointer = data_layout.data_pointer.layout();
    TargetLayoutDescription {
        canonical_triple: triple,
        llvm_data_layout: facts.llvm_data_layout,
        object_target: facts.object_target,
        architecture: facts.architecture,
        procedure_abi,
        scoop_abi_classifier,
        exception_model,
        data_layout,
        managed_pointer: pointer,
        metadata_pointer: pointer,
        stack_alignment: facts.stack_alignment,
        maximum_managed_alignment: 16,
        maximum_managed_object_size: data_layout.maximum_byte_extent() >> 1,
    }
}

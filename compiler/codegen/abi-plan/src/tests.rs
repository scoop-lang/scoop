use super::*;
use lir::*;

fn storage(ty: LirType, size: u64) -> NativeValue {
    NativeValue::new(ty, NonZeroLayout::new(size, 8).unwrap(), RefScan::None).unwrap()
}

fn planned(storage: NativeAbiStorage) -> AbiPlanningValue {
    let ty = match &storage {
        NativeAbiStorage::ZeroSized(value) => value.storage_type(),
        NativeAbiStorage::Scalar { value, .. }
        | NativeAbiStorage::Aggregate { value, .. }
        | NativeAbiStorage::Interface(value)
        | NativeAbiStorage::ScannedAggregate(value)
        | NativeAbiStorage::IntegerStorage(value) => value.storage_type(),
    };
    AbiPlanningValue {
        shape: ValueShape::Physical(ty.clone()),
        storage,
    }
}

fn input(target: LirTargetProfile) -> AbiPlanningInput {
    AbiPlanningInput {
        target,
        values: Default::default(),
        scoop: Default::default(),
        c: Default::default(),
    }
}

fn aggregate(input: &mut AbiPlanningInput, fields: Vec<LirType>) -> AbiPlanningValueId {
    let size = fields.len() as u64 * 8;
    let planned_fields = fields
        .iter()
        .enumerate()
        .map(|(i, ty)| {
            let value = input.values.alloc(planned(NativeAbiStorage::Scalar {
                value: storage(ty.clone(), 8),
                carrier: if *ty == LirType::F64 {
                    AbiCarrier::Float(FloatKind::F64)
                } else {
                    AbiCarrier::Integer(64)
                },
            }));
            AbiAggregateField {
                offset: i as u64 * 8,
                access_alignment: 8,
                value,
            }
        })
        .collect();
    input.values.alloc(planned(NativeAbiStorage::Aggregate {
        value: storage(LirType::Aggregate(fields), size),
        fields: planned_fields,
    }))
}

#[test]
fn whole_signature_accounts_for_sret_and_keeps_spilled_sse_registers_available() {
    for target in [
        scoop_target_data::LINUX_X86_64_GNU,
        scoop_target_data::LINUX_X86_64_MUSL,
    ] {
        let mut input = input(target);
        let integer = input.values.alloc(planned(NativeAbiStorage::Scalar {
            value: storage(LirType::I64, 8),
            carrier: AbiCarrier::Integer(64),
        }));
        let mixed = aggregate(&mut input, vec![LirType::F64, LirType::I64]);
        let doubles = aggregate(&mut input, vec![LirType::F64, LirType::F64]);
        let large = aggregate(&mut input, vec![LirType::I64; 3]);
        let mut arguments = vec![integer; 5];
        arguments.push(mixed);
        arguments.extend([doubles; 5]);
        let void = input.scoop.alloc(ScoopAbiRequest {
            arguments: arguments.clone(),
            result: LogicalAbiResult::Void,
        });
        let sret = input.scoop.alloc(ScoopAbiRequest {
            arguments,
            result: LogicalAbiResult::Value(large),
        });
        let plans = plan(&input).unwrap();
        assert!(matches!(
            plans.scoop(void).arguments()[5],
            AbiArgument::Direct(_)
        ));
        let signature = plans.scoop(sret);
        assert!(matches!(signature.result(), AbiReturn::Indirect(_)));
        assert!(matches!(
            signature.arguments()[5],
            AbiArgument::Indirect(..)
        ));
        assert!(
            signature.arguments()[6..10]
                .iter()
                .all(|arg| matches!(arg, AbiArgument::Direct(_)))
        );
        assert!(matches!(
            signature.arguments()[10],
            AbiArgument::Indirect(..)
        ));
    }
}

#[test]
fn batch_requests_preserve_zst_and_scanned_storage_without_leaf_classification() {
    let mut input = input(scoop_target_data::DARWIN_AARCH64);
    let empty = input.values.alloc(planned(NativeAbiStorage::ZeroSized(
        ZeroSizedValue::new(LirType::Aggregate(vec![]), ZeroSizedLayout::new(1).unwrap()).unwrap(),
    )));
    let scanned = input
        .values
        .alloc(planned(NativeAbiStorage::ScannedAggregate(
            NativeValue::new(
                LirType::Aggregate(vec![MANAGED_PTR, LirType::I64]),
                NonZeroLayout::new(16, 8).unwrap(),
                RefScan::References(vec![0]),
            )
            .unwrap(),
        )));
    let request = input.scoop.alloc(ScoopAbiRequest {
        arguments: vec![empty, scanned],
        result: LogicalAbiResult::Value(empty),
    });
    let plans = plan(&input).unwrap();
    let signature = plans.scoop(request);
    assert!(matches!(
        signature.arguments()[0],
        AbiArgument::ElidedZst(_)
    ));
    assert!(matches!(
        signature.arguments()[1],
        AbiArgument::Indirect(..)
    ));
    assert!(matches!(signature.result(), AbiReturn::ElidedZst(_)));
}

#[test]
fn canonical_unknown_target_cannot_fall_back_to_a_procedure_abi() {
    const UNKNOWN: scoop_lir::TargetProfileId =
        match scoop_lir::TargetProfileId::new("unknown-target", 1) {
            Ok(id) => id,
            Err(_) => panic!("canonical test identity"),
        };
    let target =
        scoop_lir::LirTargetProfile::new(&UNKNOWN, scoop_target_data::DARWIN_AARCH64.description());
    assert!(
        matches!(plan(&input(target)), Err(AbiPlanError::UnsupportedTarget(id)) if id == UNKNOWN)
    );
}

#[test]
fn win64_interface_result_is_scanned_sret_and_arguments_remain_two_pointers() {
    let mut input = input(scoop_target_data::DARWIN_AARCH64);
    let value = NativeValue::new(
        LirType::Interface,
        NonZeroLayout::new(16, 8).unwrap(),
        RefScan::References(vec![0]),
    )
    .unwrap();
    let interface = input
        .values
        .alloc(planned(NativeAbiStorage::Interface(value.clone())));
    let signature = scoop::classify(
        &input,
        &ScoopAbiRequest {
            arguments: vec![interface; 3],
            result: LogicalAbiResult::Value(interface),
        },
        ProcedureAbi::Win64,
    )
    .unwrap();
    assert_eq!(signature.result(), &AbiReturn::Indirect(value));
    assert_eq!(
        signature.result().scan(),
        Some(&RefScan::References(vec![0]))
    );
    assert_eq!(signature.physical_parameter_count(), 7);
    for argument in signature.arguments() {
        let AbiArgument::Direct(AbiDirectValue::DirectParts(parts)) = argument else {
            panic!("interface arguments keep their explicit pointer carriers");
        };
        assert!(parts.coercion().is_interface(16, 8));
        assert_eq!(parts.parts()[1].byte_offset(), 8);
    }
    assert_eq!(
        signature.argument_location(2),
        Some(AbiArgumentLocation::Parts { first: 5, count: 2 })
    );
}

#[test]
fn aapcs64_narrow_scalars_have_no_llvm_extension_attribute() {
    for ty in [
        CType::Boolean,
        CType::Integer(IntegerKind::SIGNED_8),
        CType::Integer(IntegerKind::UNSIGNED_8),
        CType::Integer(IntegerKind::SIGNED_16),
        CType::Integer(IntegerKind::UNSIGNED_16),
    ] {
        assert_eq!(
            c_integer_extension(ProcedureAbi::Aapcs64, &ty),
            CIntegerExtension::None
        );
    }
}

#[test]
fn win64_c_scalars_and_indirect_values_use_the_native_convention() {
    for kind in [
        IntegerKind::SIGNED_8,
        IntegerKind::UNSIGNED_8,
        IntegerKind::SIGNED_16,
        IntegerKind::UNSIGNED_16,
    ] {
        assert_eq!(
            c_integer_extension(ProcedureAbi::Win64, &CType::Integer(kind)),
            CIntegerExtension::None
        );
    }
    assert_eq!(
        c_integer_extension(ProcedureAbi::Win64, &CType::Boolean),
        CIntegerExtension::Zero
    );
    let large = storage(LirType::Aggregate(vec![LirType::I64; 3]), 24);
    assert_eq!(
        indirect_passing(ProcedureAbi::Win64, &large),
        IndirectPassing::CallerCopy {
            alignment: std::num::NonZeroU64::new(16).unwrap()
        }
    );
}

#[test]
fn large_scoop_hfas_follow_the_target_and_copy_addresses_meet_native_alignment() {
    for target in [
        scoop_target_data::DARWIN_AARCH64,
        scoop_target_data::LINUX_AARCH64_GNU,
        scoop_target_data::LINUX_X86_64_GNU,
        scoop_target_data::LINUX_ARMV7_GNU,
        scoop_target_data::LINUX_ARMV7_MUSL,
        scoop_target_data::WASM32_WASIP1,
        scoop_target_data::WASM32_WASIP2,
        scoop_target_data::WASM32_WASIP3,
        scoop_target_data::WINDOWS_X86_64_MSVC_UCRT,
    ] {
        let mut input = input(target);
        let hfa = aggregate(&mut input, vec![LirType::F64; 4]);
        let large = aggregate(&mut input, vec![LirType::F64; 6]);
        let request = input.scoop.alloc(ScoopAbiRequest {
            arguments: vec![hfa, large],
            result: LogicalAbiResult::Value(hfa),
        });
        let plans = plan(&input).unwrap();
        let signature = plans.scoop(request);
        let AbiArgument::Indirect(_, copy) = signature.arguments()[1] else {
            panic!("six doubles need memory");
        };
        match procedure_abi(target).unwrap() {
            ProcedureAbi::DarwinAarch64 | ProcedureAbi::Aapcs64 => {
                let AbiArgument::Direct(AbiDirectValue::DirectParts(arg)) =
                    &signature.arguments()[0]
                else {
                    panic!("HFA is direct");
                };
                let AbiReturn::Direct(AbiDirectValue::DirectParts(result)) = signature.result()
                else {
                    panic!("HFA returns in FP registers");
                };
                assert_eq!(arg.parts(), result.parts());
                assert_eq!(
                    arg.parts()[0].carrier(),
                    AbiCarrier::Array {
                        element: AbiArrayElement::F64,
                        count: 4
                    }
                );
                assert_eq!(
                    arg.coercion()
                        .stack_alignment()
                        .map(std::num::NonZeroU64::get),
                    (procedure_abi(target).unwrap() == ProcedureAbi::Aapcs64).then_some(8)
                );
                assert!(matches!(copy, IndirectPassing::CallerCopy { .. }));
                assert_eq!(copy.alignment().get(), 8);
            }
            ProcedureAbi::Aapcs32Vfp => {
                assert!(matches!(copy, IndirectPassing::ByValue { .. }));
                assert!(!signature.result().is_indirect());
            }
            ProcedureAbi::SysvAmd64 | ProcedureAbi::WasmBasic => {
                assert!(matches!(
                    signature.arguments()[0],
                    AbiArgument::Indirect(_, IndirectPassing::ByValue { .. })
                ));
                assert!(matches!(copy, IndirectPassing::ByValue { .. }));
                assert!(signature.result().is_indirect());
            }
            ProcedureAbi::Win64 => {
                assert!(matches!(copy, IndirectPassing::CallerCopy { .. }));
                assert_eq!(copy.alignment().get(), 16);
                assert!(signature.result().is_indirect());
            }
        }
    }
}

#[test]
fn both_request_arenas_are_classified_in_order_and_failure_stops_planning() {
    let mut input = input(scoop_target_data::LINUX_X86_64_GNU);
    let value = input.values.alloc(planned(NativeAbiStorage::Scalar {
        value: storage(LirType::F64, 8),
        carrier: AbiCarrier::Float(FloatKind::F64),
    }));
    let mut ids = Vec::new();
    for count in [2, 0, 1] {
        let scoop = input.scoop.alloc(ScoopAbiRequest {
            arguments: vec![value; count],
            result: LogicalAbiResult::Void,
        });
        let c = input.c.alloc(CAbiRequest {
            arguments: vec![
                CAbiValueInput {
                    value,
                    ty: CType::Float(FloatKind::F64)
                };
                count
            ],
            result: LogicalCAbiResult::Void,
        });
        ids.push((scoop, c, count));
    }
    let plans = plan(&input).unwrap();
    for (scoop, c, count) in ids {
        assert_eq!(plans.scoop(scoop).arguments().len(), count);
        assert_eq!(plans.c(c).params.len(), count);
    }
    let mut visited = Vec::new();
    let abi = procedure_abi(input.target).unwrap();
    let result = input.try_plan(
        |request| scoop::classify(&input, request, abi),
        |request| {
            visited.push(request.arguments.len());
            if request.arguments.is_empty() {
                return Err(ValueBindingError::InvalidCoercion);
            }
            c::classify(&input, request, abi)
        },
    );
    assert!(matches!(result, Err(ValueBindingError::InvalidCoercion)));
    assert_eq!(visited, [2, 0]);
}

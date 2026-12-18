use super::*;
use object::ObjectSection;
use scoop_lir::OptimizationMode;

pub(super) fn lookup_module(exhaustive: bool) -> Module {
    let mut module = values_module();
    module.target.globals = Arena::new();
    let values = (0..12)
        .map(|index| {
            let text = format!("lookup-{index}");
            module.target.globals.alloc(Global {
                address_kind: PointerKind::Managed,
                scan: RefScan::None,
                init: GlobalInit::StringConst {
                    identity: immortal_string_identity(&text),
                    value: text,
                },
            })
        })
        .collect::<Vec<_>>();
    let mut blocks = Arena::new();
    let otherwise = blocks.alloc(BasicBlock {
        terminator_origin: Default::default(),
        name: "default".into(),
        instructions: Vec::new().into(),
        terminator: if exhaustive {
            Terminator::Unreachable
        } else {
            Terminator::Return {
                value: Some(Value::Global(values[0])),
            }
        },
    });
    let cases = values
        .iter()
        .enumerate()
        .map(|(index, &global)| {
            let result = blocks.alloc(BasicBlock {
                terminator_origin: Default::default(),
                name: format!("result-{index}"),
                instructions: Vec::new().into(),
                terminator: Terminator::Return {
                    value: Some(Value::Global(global)),
                },
            });
            (index as u64, result)
        })
        .collect();
    let entry = blocks.alloc(BasicBlock {
        terminator_origin: Default::default(),
        name: "switch".into(),
        instructions: Vec::new().into(),
        terminator: Terminator::Switch {
            domain: scoop_lir::SwitchDomain::Integer(scoop_lir::IntegerKind::UNSIGNED_64),
            weights: None,
            value: Value::Param(0),
            cases,
            otherwise,
        },
    });
    module.functions = vec![Function {
        debug_name: Default::default(),
        debug_variables: Vec::new(),
        debug_signature: Default::default(),
        debug_origin: Default::default(),
        execution: scoop_lir::NativeExecution {
            call_targets: CallTargets::default(),
            callable_body: callable_body("lookup"),
            signature: plain_scoop_signature(vec![LirType::I64], MANAGED_PTR),
            safepoints: scoop_lir::SafepointIdentities::default(),
        },
        gc_effect: GcEffect::NoGc,
        locals: Arena::new(),
        temps: Arena::new(),
        blocks,
        entry,
    }];
    module.target.output = scoop_lir::LirOutput::Library;
    module
}

#[test]
fn machine_lookup_tables_are_owned_and_absent_tables_are_pruned() {
    for target in [
        scoop_target_data::DARWIN_AARCH64_ID,
        scoop_target_data::LINUX_X86_64_GNU_ID,
        scoop_target_data::LINUX_X86_64_MUSL_ID,
    ] {
        for (mode, exhaustive) in [
            (OptimizationMode::Debug, true),
            (OptimizationMode::Release, false),
            (OptimizationMode::Release, true),
        ] {
            let mut module = lookup_module(exhaustive);
            module.target.meta = string_metadata_for(scoop_target_data::layout(target).unwrap());
            let input = scoop_lir::ConeLirOutput::try_new(module, Vec::new()).unwrap();
            let profile = ValidatedBackendProfile::for_selection(
                scoop_target_data::selection(target).unwrap(),
            )
            .unwrap()
            .with_optimization(mode);
            let emitted = emit_object_set(
                &input,
                &scoop_lir::ConeCoordinate::reserved_single_file(),
                &[scoop_identity::ConeIdentity::CORE],
                scoop_lir::EntryProductionSourceV1::Library,
                profile,
                std::num::NonZeroUsize::MIN,
            )
            .unwrap();
            let member = emitted
                .members
                .iter()
                .find(|member| matches!(member.units.kind(), ScoopLirObjectKindV1::CallableBody(_)))
                .unwrap();
            let plan = member
                .units
                .definition_plans()
                .iter()
                .filter_map(|id| emitted.production.canonical_definitions().plan(*id))
                .find(|plan| {
                    plan.definition_role() == scoop_lir::StrongDefinitionRole::CallableBody
                })
                .unwrap();
            let atom =
                crate::callable_constants::atom(plan, scoop_lir::CallableConstantKind::Relocatable)
                    .unwrap();
            let boundary = plan
                .atom_boundaries()
                .iter()
                .find(|boundary| boundary.atom() == atom);
            let bytes = member.bytes.clone();
            let file = object::File::parse(bytes.as_slice()).unwrap();
            assert_eq!(
                boundary.is_some(),
                mode == OptimizationMode::Release
                    && (target == scoop_target_data::DARWIN_AARCH64_ID
                        || (exhaustive && target == scoop_target_data::LINUX_X86_64_GNU_ID)),
                "{target:?}/{mode:?}: {:?}",
                file.sections()
                    .map(|section| section.name().unwrap().to_string())
                    .collect::<Vec<_>>()
            );
            if let Some(boundary) = boundary {
                let normalization = input
                    .module()
                    .target
                    .meta
                    .target_profile
                    .contract()
                    .native_symbol_normalization();
                let start = file
                    .symbol_by_name(
                        &normalization
                            .compiler_generated_object_symbol(boundary.start().symbol().as_str()),
                    )
                    .unwrap();
                let end = file
                    .symbol_by_name(
                        &normalization
                            .compiler_generated_object_symbol(boundary.end().symbol().as_str()),
                    )
                    .unwrap();
                let section = file
                    .section_by_index(start.section_index().unwrap())
                    .unwrap();
                assert_eq!(end.address() - start.address(), section.size());
                // A backend can implement one case using the fallthrough.
                let entries = section.relocations().count();
                assert!((11..=12).contains(&entries), "{target:?}: {entries}");
                assert_eq!(section.size(), entries as u64 * 8);
                if target == scoop_target_data::DARWIN_AARCH64_ID {
                    assert_eq!(section.segment_name().unwrap(), Some("__DATA_CONST"));
                } else {
                    assert_eq!(section.name().unwrap(), ".data.rel.ro.scoop.constants");
                }
            }
        }
    }
}

use super::*;
use object::{Object, ObjectSection};
use scoop_profile::{BodyId, BodyKey, BodyLayout, Counter, Location, Position, PositionKind};

#[test]
fn profiling_counters_survive_production_object_emission() {
    for (target, odr) in [
        scoop_target_data::DARWIN_AARCH64_ID,
        scoop_target_data::LINUX_X86_64_GNU_ID,
        scoop_target_data::LINUX_X86_64_MUSL_ID,
        scoop_target_data::WINDOWS_X86_64_MSVC_UCRT_ID,
        scoop_target_data::WINDOWS_X86_64_MINGW_UCRT_ID,
        scoop_target_data::WINDOWS_X86_64_MINGW_MSVCRT_ID,
    ]
    .into_iter()
    .flat_map(|target| [false, true].map(|odr| (target, odr)))
    {
        let mut module = values_module();
        module.target.output = scoop_lir::LirOutput::Library;
        module.target.meta = string_metadata_for(scoop_target_data::layout(target).unwrap());
        if odr {
            module.functions[0].execution.callable_body = odr_callable_body("profiled-shared");
            refresh_test_safepoints(&mut module.functions[0]);
        }
        for function in &mut module.functions {
            let key = BodyKey {
                body: BodyId::from_key(function.execution.callable_body.identity_record().key()),
                fingerprint: scoop_wire::Digest256::from_array([7; 32]).into(),
            };
            module.target.meta.profile_bodies.push(BodyLayout {
                key,
                name: function.debug_name.clone(),
                positions: [PositionKind::Entry, PositionKind::Block]
                    .map(|kind| Position { kind })
                    .to_vec(),
            });
            if odr {
                continue;
            }
            for position in 0..2 {
                function.blocks[function.entry].instructions.insert(
                    position,
                    Instruction::ProfileCounter(scoop_profile::Observation {
                        step: std::num::NonZeroU32::MIN,
                        relation: None,
                        counter: Counter {
                            location: Location {
                                body: key,
                                position: position as u32,
                            },
                            inlined_at: Vec::new(),
                        },
                    }),
                );
            }
        }
        let map = crate::profiling::profile_map(&module, "test-target");
        assert_eq!(map.records.len(), module.functions.len());
        for record in &map.records {
            assert_eq!(record.has_dedicated_entry(), odr);
            if odr {
                assert_eq!(record.physical_count(), 1);
            }
            assert_eq!(
                record
                    .block_counters
                    .iter()
                    .flatten()
                    .copied()
                    .collect::<Vec<_>>(),
                [0]
            );
        }
        let input = scoop_lir::ConeLirOutput::try_new(module, Vec::new()).unwrap();
        let profile =
            ValidatedBackendProfile::for_selection(scoop_target_data::selection(target).unwrap())
                .unwrap()
                .with_optimization(scoop_lir::OptimizationMode::Release);
        let emitted = emit_object_set(
            &input,
            &scoop_lir::ConeCoordinate::reserved_single_file(),
            &[scoop_identity::ConeIdentity::CORE],
            scoop_lir::EntryProductionSourceV1::Library,
            profile,
            std::num::NonZeroUsize::MIN,
        )
        .unwrap_or_else(|error| panic!("{target:?}/ODR={odr}: {error}"));
        let partition =
            scoop_lir::ProducerUnitPartitionV1::from_foundation(&emitted.foundation).unwrap();
        let plans = scoop_slib::PlannedLinkObjectMemberSetV1::new(
            emitted.target(),
            &partition,
            emitted
                .members
                .iter()
                .map(|member| {
                    scoop_slib::CanonicalScoopLirObjectUnitSetV1::new(
                        member.units.definition_plans().to_vec(),
                    )
                    .unwrap()
                })
                .collect(),
            Vec::new(),
        )
        .unwrap();
        let symbols = scoop_slib::PlannedStrongObjectSymbolSetV1::new(
            emitted.target(),
            emitted.production.canonical_definitions(),
            &plans,
        )
        .unwrap();
        let mut instrumented = 0;
        for member in &emitted.members {
            let sections = scoop_slib::validate_scoop_lir_llvm_22_1_object_envelope_v1(
                emitted.target(),
                &member.bytes,
            )
            .unwrap()
            .into_sections();
            let id = plans
                .member_for_definition(member.units.definition_plans()[0])
                .unwrap();
            let definitions = scoop_slib::read_member_object_definitions_v1(
                &member.bytes,
                sections,
                symbols.member(id).unwrap(),
            )
            .unwrap();
            scoop_slib::verify_member_object_relocations_v1(definitions)
                .unwrap_or_else(|error| panic!("{target:?}: {error:?}"));
            let file = object::File::parse(member.bytes.as_slice()).unwrap();
            let has_counters = file.sections().any(|section| {
                let name = section.name().unwrap_or_default();
                name.contains("prf_cnts") || name.starts_with(".lprfc")
            });
            if matches!(member.units.kind(), ScoopLirObjectKindV1::CallableBody(_)) {
                assert!(has_counters, "{target:?}: callable lost profile counters");
                instrumented += 1;
            } else {
                assert!(!has_counters, "metadata does not own callable counts");
            }
        }
        assert_eq!(instrumented, map.records.len());
    }
}

#[test]
fn profiling_sets_llvm_module_summary_from_the_linked_distribution() {
    use scoop_profile::{Feedback, IndexedRecord, ProfileMap, Record};

    let mut module = values_module();
    let symbol = module.functions[0].symbol().to_owned();
    let key = BodyKey {
        body: BodyId::from_key(
            module.functions[0]
                .execution
                .callable_body
                .identity_record()
                .key(),
        ),
        fingerprint: scoop_wire::Digest256::from_array([7; 32]).into(),
    };
    let body = BodyLayout {
        key,
        name: "helper".into(),
        positions: [PositionKind::Entry, PositionKind::Block]
            .map(|kind| Position { kind })
            .into(),
    };
    let mut record = Record::new(
        symbol.clone(),
        key,
        (0..2)
            .map(|position| Counter {
                location: Location {
                    body: key,
                    position,
                },
                inlined_at: vec![],
            })
            .collect(),
    );
    record.block_counters = vec![Some(0), Some(1), None];
    let raw = IndexedRecord {
        memop_sizes: Vec::new(),
        name: symbol.into_bytes(),
        hash: record.hash,
        counts: vec![10, 90],
    };
    let caller = BodyKey {
        fingerprint: scoop_wire::Digest256::from_array([8; 32]).into(),
        body: BodyId::from_key(odr_callable_body("profile-caller").identity_record().key()),
    };
    let caller_body = BodyLayout {
        key: caller,
        name: "caller".into(),
        positions: [PositionKind::Entry, PositionKind::Call]
            .map(|kind| Position { kind })
            .into(),
    };
    let copy = Record::new(
        "caller".into(),
        caller,
        vec![Counter {
            location: Location {
                body: key,
                position: 0,
            },
            inlined_at: vec![scoop_profile::InlineOrigin::Call(Location {
                body: caller,
                position: 1,
            })],
        }],
    );
    let caller_raw = IndexedRecord {
        memop_sizes: Vec::new(),
        name: b"caller".to_vec(),
        hash: copy.hash,
        counts: vec![90, 1],
    };
    let map = ProfileMap {
        schema: scoop_profile::SCHEMA,
        target: "test".into(),
        receivers: None,
        bodies: vec![body, caller_body],
        records: vec![record, copy],
    };
    let feedback = Feedback::from_records("test", &[map], &[raw, caller_raw]).unwrap();
    assert_eq!(
        feedback.count(Location {
            body: key,
            position: 0
        }),
        scoop_profile::Count::Observed {
            value: 100,
            partial: false
        }
    );
    let entries = feedback.entry_counts([key], &[]);
    module.target.meta.machine_profile = Some(scoop_lir::MachineProfile {
        program: feedback.program,
        entries,
    });

    let ir = ir_of(&module);
    for field in [
        r#"!"ProfileSummary""#,
        r#"!"function_entry_count", i64 10"#,
        r#"!"InstrProf""#,
        r#"!"TotalCount", i64 100"#,
        r#"!"MaxFunctionCount", i64 10"#,
        r#"!"MaxInternalCount", i64 90"#,
        r#"!"NumFunctions", i64 2"#,
        r#"!"NumCounts", i64 2"#,
        "!{i32 990000, i64 10, i32 2}",
    ] {
        assert!(ir.contains(field), "{field}: {ir}");
    }
    module
        .target
        .meta
        .machine_profile
        .as_mut()
        .unwrap()
        .program
        .total_count = None;
    assert!(!ir_of(&module).contains(r#"!"ProfileSummary""#));
}

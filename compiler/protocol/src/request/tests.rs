use std::path::Path;

use scoop_wire::{WireErrorKind, decode_canonical, encode};

use super::*;
use crate::Instrumentation;

mod check;
mod documentation;

#[test]
fn expanded_input_retains_configuration_and_rejects_invalid_diagnostic_spans() {
    let CurrentConeRequestV1::ExpandedCone { mut config } =
        crate::test_support::manifest("library")
    else {
        panic!()
    };
    config
        .manifest_text
        .push_str("[native]\ninclude = [{sysroot = 'backend/include'}, 'local/include']\n");
    config.manifest = scoop_manifest::parse_cone_manifest(&config.manifest_text, &[]).unwrap();
    config.metadata.keywords = vec!["数据库".into(), "driver".into()];
    let encoded = serde_json::to_vec(&config).unwrap();
    let decoded: crate::package::ExpandedConeInputV1 = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(decoded, *config);
    let compiler = decoded.into_compiler_projection();
    assert_eq!(compiler.metadata, Default::default());
    assert_eq!(compiler.manifest_text, config.manifest_text);
    config.manifest_text.clear();
    assert!(matches!(
        ScoopcBuildRequestV1::new(
            CurrentConeRequestV1::ExpandedCone { config }, Vec::new(), Vec::new(),
            TrustedCoreRequestV1::Bootstrap, target(), ScoopcOutputRequestV1::Check,
            DiagnosticOutputPolicyV1::Structured, StageDumpPolicyV1::None,
        ),
        Err(ProtocolValidationError::InvalidExpandedCone(message)) if message.contains("diagnostic span")
    ));
}

fn path(value: &str) -> HostPathCarrier {
    HostPathCarrier::from_path(Path::new(value)).unwrap()
}

fn target() -> TargetSelectionRequestV1 {
    TargetSelectionRequestV1::new("aarch64-apple-darwin".to_owned()).unwrap()
}

#[test]
fn feedback_input_path_round_trips_without_becoming_a_language_input() {
    let build = ScoopcBuildRequestV1::new(
        crate::test_support::manifest("library"),
        vec![],
        vec![],
        TrustedCoreRequestV1::Bootstrap,
        target(),
        path("output.slib"),
        DiagnosticOutputPolicyV1::Structured,
        StageDumpPolicyV1::None,
    )
    .unwrap()
    .with_optimization(OptimizationMode::Release)
    .with_profile_optimizations(scoop_profile::ProfileOptimizations {
        counter_layout: scoop_profile::CounterLayout::Local,
        switch_weights: true,
        loop_unroll: true,
        callable_targets: true,
        copy_lengths: true,
    })
    .with_profile_use(Some(path("training 数据 %/profile.json")));
    let request = ScoopcRequestEnvelopeV1::new(RequestCorrelationId::from_array([13; 16]), build);
    let decoded = decode_canonical::<DecodedScoopcRequestEnvelopeV1>(&encode(&request).unwrap())
        .unwrap()
        .validate()
        .unwrap();
    assert_eq!(decoded, request);
    let training = request
        .build()
        .clone()
        .with_profile_use(None)
        .with_instrumentation(Instrumentation::Generate)
        .with_profile_optimizations(scoop_profile::ProfileOptimizations {
            counter_layout: scoop_profile::CounterLayout::Tree,
            ..Default::default()
        });
    let training =
        ScoopcRequestEnvelopeV1::new(RequestCorrelationId::from_array([14; 16]), training);
    assert_eq!(
        decode_canonical::<DecodedScoopcRequestEnvelopeV1>(&encode(&training).unwrap())
            .unwrap()
            .validate()
            .unwrap(),
        training
    );
}

#[test]
fn core_manifest_request_round_trips_without_a_default_source_slot() {
    let request = ScoopcRequestEnvelopeV1::new(
        RequestCorrelationId::from_array([72; 16]),
        ScoopcBuildRequestV1::new(
            crate::test_support::manifest("edited-library"),
            vec![path("helper.slib")],
            vec![path("support.slib")],
            TrustedCoreRequestV1::Bootstrap,
            target(),
            path("custom-output/core.slib"),
            DiagnosticOutputPolicyV1::Structured,
            StageDumpPolicyV1::None,
        )
        .unwrap(),
    );
    let decoded = decode_canonical::<DecodedScoopcRequestEnvelopeV1>(&encode(&request).unwrap())
        .unwrap()
        .validate()
        .unwrap();
    assert_eq!(decoded.build().direct_slibs(), &[path("helper.slib")]);
    assert_eq!(decoded.build().support_slibs(), &[path("support.slib")]);
    assert_eq!(decoded, request);
    let release = ScoopcRequestEnvelopeV1::new(
        request.request_id(),
        request
            .build()
            .clone()
            .with_optimization(OptimizationMode::Release),
    );
    let bytes = encode(&release).unwrap();
    assert_ne!(bytes, encode(&request).unwrap());
    let decoded = decode_canonical::<DecodedScoopcRequestEnvelopeV1>(&bytes)
        .unwrap()
        .validate()
        .unwrap();
    assert_eq!(decoded.build().optimization(), OptimizationMode::Release);
    assert_eq!(decoded.build().target(), request.build().target());
    assert!(decode_canonical::<OptimizationMode>(&[3]).is_err());

    for mode in [Instrumentation::Off, Instrumentation::Generate] {
        let request = ScoopcRequestEnvelopeV1::new(
            request.request_id(),
            request.build().clone().with_instrumentation(mode),
        );
        assert_eq!(
            decode_canonical::<DecodedScoopcRequestEnvelopeV1>(&encode(&request).unwrap())
                .unwrap()
                .validate()
                .unwrap(),
            request,
        );
    }

    for mode in [
        IrTemplateExport::Off,
        IrTemplateExport::Default,
        IrTemplateExport::Full,
    ] {
        let exporting = ScoopcRequestEnvelopeV1::new(
            request.request_id(),
            request.build().clone().with_export_ir(mode),
        );
        let decoded =
            decode_canonical::<DecodedScoopcRequestEnvelopeV1>(&encode(&exporting).unwrap())
                .unwrap()
                .validate()
                .unwrap();
        assert_eq!(decoded.build().export_ir(), mode);
        assert_eq!(decoded.build().target(), request.build().target());
        assert_eq!(decoded, exporting);
    }

    let debug = encode(&request).unwrap();
    let optimization = changed_scalar(&debug, &bytes);
    let mut unknown = bytes;
    assert_eq!(unknown[optimization], 2);
    unknown[optimization] = 3;
    assert!(decode_canonical::<DecodedScoopcRequestEnvelopeV1>(&unknown).is_err());

    let policy = "calls=direct,poll=16".parse().unwrap();
    let tuned = ScoopcRequestEnvelopeV1::new(
        request.request_id(),
        release.build().clone().with_optimizer(policy),
    );
    let decoded = decode_canonical::<DecodedScoopcRequestEnvelopeV1>(&encode(&tuned).unwrap())
        .unwrap()
        .validate()
        .unwrap();
    assert_eq!(decoded.build().optimizer(), policy);

    let paths = NativeBuildPathsV1 {
        sysroot: path("sysroot"),
        cache: path("cache"),
    };
    let native = request
        .build()
        .clone()
        .with_native_build(Some(paths.clone()));
    let native = ScoopcRequestEnvelopeV1::new(request.request_id(), native);
    let decoded = decode_canonical::<DecodedScoopcRequestEnvelopeV1>(&encode(&native).unwrap())
        .unwrap()
        .validate()
        .unwrap();
    assert_eq!(decoded.build().native_build(), Some(&paths));
    let test = ScoopcRequestEnvelopeV1::new(
        request.request_id(),
        request
            .build()
            .clone()
            .with_purpose(crate::CompilationPurpose::Test)
            .unwrap(),
    );
    let bytes = encode(&test).unwrap();
    assert_ne!(bytes, encode(&request).unwrap());
    assert_eq!(
        decode_canonical::<DecodedScoopcRequestEnvelopeV1>(&bytes)
            .unwrap()
            .validate()
            .unwrap(),
        test
    );
    let purpose = changed_scalar(&debug, &bytes);
    let mut unknown_purpose = bytes;
    assert_eq!(unknown_purpose[purpose], 2);
    unknown_purpose[purpose] = 3;
    assert!(decode_canonical::<DecodedScoopcRequestEnvelopeV1>(&unknown_purpose).is_err());
    let mut missing = encode(request.build()).unwrap();
    let purpose_key = changed_scalar(&missing, &encode(test.build()).unwrap()) - 1;
    assert_eq!(&missing[purpose_key..purpose_key + 2], &[11, 1]);
    missing.drain(purpose_key..purpose_key + 2);
    assert!((0xa1..=0xb7).contains(&missing[0]));
    missing[0] -= 1;
    assert!(decode_canonical::<super::decode::DecodedScoopcBuildRequestV1>(&missing).is_err());
}

fn changed_scalar(baseline: &[u8], changed: &[u8]) -> usize {
    assert_eq!(baseline.len(), changed.len());
    let mut differences = baseline
        .iter()
        .zip(changed)
        .enumerate()
        .filter_map(|(i, (a, b))| (a != b).then_some(i));
    let index = differences.next().expect("one scalar changed");
    assert!(
        differences.next().is_none(),
        "only one scalar should change"
    );
    index
}

#[test]
fn request_constructor_closes_single_file_protocol_combinations() {
    let single_file = ScoopcBuildRequestV1::new(
        CurrentConeRequestV1::SingleFile {
            source: path("main.scoop"),
        },
        Vec::new(),
        Vec::new(),
        TrustedCoreRequestV1::ArtifactSlot {
            artifact: path("core.slib"),
        },
        target(),
        path("main.slib"),
        DiagnosticOutputPolicyV1::Human,
        StageDumpPolicyV1::None,
    )
    .unwrap();
    assert_eq!(single_file.purpose(), crate::CompilationPurpose::Production);
    assert_eq!(
        single_file
            .with_purpose(crate::CompilationPurpose::Test)
            .unwrap_err(),
        ProtocolValidationError::TestRequiresManifest
    );
    let error = ScoopcBuildRequestV1::new(
        CurrentConeRequestV1::SingleFile {
            source: path("main.scoop"),
        },
        Vec::new(),
        Vec::new(),
        TrustedCoreRequestV1::Bootstrap,
        target(),
        path("main.slib"),
        DiagnosticOutputPolicyV1::Human,
        StageDumpPolicyV1::Files {
            stages: crate::StageDumpSet::one(crate::StageDumpKindV1::Hir),
            directory: path("dump"),
        },
    )
    .unwrap_err();
    assert_eq!(
        error,
        ProtocolValidationError::InvalidCurrentCoreCombination
    );

    let request = ScoopcBuildRequestV1::new(
        CurrentConeRequestV1::SingleFile {
            source: path("main.scoop"),
        },
        vec![path("dependency.slib")],
        Vec::new(),
        TrustedCoreRequestV1::ArtifactSlot {
            artifact: path("core.slib"),
        },
        target(),
        path("main.slib"),
        DiagnosticOutputPolicyV1::Human,
        StageDumpPolicyV1::None,
    )
    .unwrap();
    assert_eq!(request.direct_slibs(), &[path("dependency.slib")]);
}

struct RawCurrentCone {
    fields: u64,
    tag: u64,
}

impl WireEncode for RawCurrentCone {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        encoder.map(self.fields)?;
        encoder.field(0)?;
        encoder.unsigned(self.tag)
    }
}

#[test]
fn current_cone_reader_distinguishes_unknown_tag_and_wrong_sum_length() {
    let error = decode_canonical::<DecodedCurrentConeRequestV1>(
        &encode(&RawCurrentCone { fields: 1, tag: 9 }).unwrap(),
    )
    .unwrap_err();
    assert_eq!(error.kind(), &WireErrorKind::UnknownTag { tag: 9 });

    let error = decode_canonical::<DecodedCurrentConeRequestV1>(
        &encode(&RawCurrentCone { fields: 1, tag: 3 }).unwrap(),
    )
    .unwrap_err();
    assert_eq!(
        error.kind(),
        &WireErrorKind::InvalidLength {
            expected: 2,
            actual: 1,
        }
    );
}

#[test]
fn removed_manifest_root_request_tag_is_rejected() {
    let error = decode_canonical::<DecodedCurrentConeRequestV1>(&[0xa1, 0x00, 0x01]).unwrap_err();
    assert_eq!(error.kind(), &WireErrorKind::UnknownTag { tag: 1 });
}

#[test]
fn target_request_retains_native_tool_paths_and_rejects_the_old_shape() {
    for (compiler, sysroot) in [
        (None, None),
        (Some(path("/opt/musl/bin/musl-gcc")), None),
        (
            Some(path("/opt/gcc/bin/gcc")),
            Some(path("/opt/target sysroot")),
        ),
    ] {
        let request = TargetSelectionRequestV1::new("x86_64-unknown-linux-gnu".into())
            .unwrap()
            .with_native_toolchain(compiler, sysroot, Some(path("/tools/compiler cxx")))
            .with_sysroot(Some(path("/Scoop sysroot")));
        let decoded =
            decode_canonical::<DecodedTargetSelectionRequestV1>(&encode(&request).unwrap())
                .unwrap()
                .validate()
                .unwrap();
        assert_eq!(decoded, request);
    }
    let old_shape = [0xa1, 0x01, 0x61, b'x'];
    let error = decode_canonical::<DecodedTargetSelectionRequestV1>(&old_shape).unwrap_err();
    assert!(matches!(
        error.kind(),
        WireErrorKind::InvalidLength {
            expected: 4,
            actual: 1
        }
    ));
    let multiple_drivers = [
        0xa4, 0x01, 0x61, b'x', 0x02, 0x84, 0, 0x82, 0, 0, 0x80, 0x80, 0x03, 0x80, 0x04, 0,
    ];
    let error = decode_canonical::<DecodedTargetSelectionRequestV1>(&multiple_drivers).unwrap_err();
    assert!(matches!(
        error.kind(),
        WireErrorKind::InvalidLength {
            expected: 1,
            actual: 2
        }
    ));
}

#[test]
fn target_request_transports_completed_tool_discovery() {
    let record = b"resolved tool invocation".to_vec();
    let minimum = scoop_lir::DarwinPackedVersionV1::from_components(15, 2, 1).unwrap();
    let request = target()
        .with_apple_minimum_os(Some(minimum))
        .with_resolved_toolchain(record.clone());
    let decoded = decode_canonical::<DecodedTargetSelectionRequestV1>(&encode(&request).unwrap())
        .unwrap()
        .validate()
        .unwrap();
    assert_eq!(decoded, request);
    assert_eq!(decoded.resolved_toolchain(), Some(record.as_slice()));
    assert!(decoded.compiler().is_none());
    assert!(decoded.native_sysroot().is_none());
    assert!(decoded.cxx_compiler().is_none());
}

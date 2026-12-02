use super::*;
use object::{Architecture, Object};

#[test]
fn shared_native_cache_keeps_darwin_architectures_separate() {
    let directory = tempfile::tempdir().unwrap();
    let manifest = manifest(
        &directory.path().join("cone"),
        "int answer(void); int answer(void) { return 42; }\n",
    );
    let cache = directory.path().join("cache");
    let mut outputs = Vec::new();
    for (triple, architecture) in [
        ("aarch64-apple-darwin", Architecture::Aarch64),
        ("x86_64-apple-darwin", Architecture::X86_64),
    ] {
        let target = ResolvedTargetProfile::resolve(triple).unwrap();
        let prepare = || {
            prepare_native_objects(
                &manifest,
                target.lir_target(),
                target.apple_minimum_os(),
                || Ok(&target),
                OptimizationMode::Release,
                &crate::development_runtime_root(),
                &cache,
                scoop_protocol::CompilationPurpose::Production,
                std::num::NonZeroUsize::new(1).unwrap(),
            )
            .unwrap()
        };
        let cold = prepare();
        let bytes = std::fs::read(&cold.objects()[0]).unwrap();
        let object = object::File::parse(bytes.as_slice()).unwrap();
        assert_eq!(object.architecture(), architecture, "{triple}");
        assert_eq!(prepare(), cold);
        outputs.push(cold);
    }
    assert_ne!(outputs[0].key(), outputs[1].key());
    assert_ne!(outputs[0].objects(), outputs[1].objects());
}

#[test]
fn shared_native_cache_recompiles_for_a_new_deployment() {
    use object::ObjectSymbol;
    use scoop_target_data::ApplePlatform;

    let directory = tempfile::tempdir().unwrap();
    let manifest = manifest(
        &directory.path().join("cone"),
        "#if __ENVIRONMENT_MAC_OS_X_VERSION_MIN_REQUIRED__ >= 260000\nint newer(void) { return 2; }\n#else\nint older(void) { return 1; }\n#endif\n",
    );
    for (major, symbol) in [(15, "_older"), (26, "_newer"), (15, "_older")] {
        let version = scoop_lir::DarwinPackedVersionV1::from_components(major, 0, 0).unwrap();
        let target = ResolvedTargetProfile::resolve_with(
            "aarch64-apple-darwin",
            &crate::CToolchainOptions {
                deployment: crate::AppleDeploymentOptions::for_platform(
                    ApplePlatform::MacOs,
                    version,
                ),
                ..Default::default()
            },
        )
        .unwrap();
        let objects = prepare_native_objects(
            &manifest,
            target.lir_target(),
            target.apple_minimum_os(),
            || Ok(&target),
            OptimizationMode::Release,
            &crate::development_runtime_root(),
            &directory.path().join("cache"),
            scoop_protocol::CompilationPurpose::Production,
            std::num::NonZeroUsize::MIN,
        )
        .unwrap();
        let bytes = std::fs::read(&objects.objects()[0]).unwrap();
        let object = object::File::parse(bytes.as_slice()).unwrap();
        assert!(
            object.symbols().any(|s| s.name() == Ok(symbol)),
            "{major}: {symbol}"
        );
    }
}

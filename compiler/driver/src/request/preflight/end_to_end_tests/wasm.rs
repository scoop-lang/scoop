//! Compile the platform's actual core, including ordinary non-generic bodies.
use super::*;
use scoop_target_data::WASM32_GC;

#[test]
fn core_produces_wasm_members_without_a_native_toolchain() {
    let temp = tempfile::tempdir().unwrap();
    let core = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sysroot/src/scoop.core");
    let output = temp.path().join("scoop.core.slib");
    let request = SingleConeBuildRequest::new_selected(
        crate::request::test_support::expanded_fixture(ManifestRootLocator::cone_directory(core)),
        ExplicitDependencyInputs::new(vec![], vec![]),
        TrustedCoreInput::BootstrapSelf,
        crate::request::target::SelectedTarget::WasmGc(WASM32_GC),
        SlibOutputDestination::new(&output).unwrap().into(),
        DiagnosticOutputPolicy::Human,
        StageDumpPolicy::None,
    )
    .unwrap();
    request
        .build_and_publish()
        .unwrap_or_else(|error| panic!("{error}"));
    let file = scoop_slib::ArtifactFile::open(&output, WASM32_GC).unwrap();
    let artifact = DecodedSlibEnvelope::from_artifact(&file)
        .unwrap()
        .wasm()
        .unwrap();
    let members = artifact.wasm_members().unwrap();
    assert_eq!(members.cone, ConeIdentity::CORE);
    assert!(!members.interface.definitions.is_empty());
    assert!(members.interface.entry.is_none());
}

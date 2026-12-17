//! Compile the platform's actual core, including ordinary non-generic bodies.
use super::*;
use scoop_target_data::WASM32_GC;

#[test]
fn core_lowers_to_mir_without_a_native_toolchain() {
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
        StageDumpPolicy::Stages(scoop_protocol::StageDumpSet::one(StageDumpKind::Mir)),
    )
    .unwrap();
    let result = request.compile(true).unwrap();
    let dump = &result.emitted_dumps()[0];
    assert_eq!(dump.kind(), StageDumpKind::Mir);
    assert!(dump.text().contains("class ArrayList<"));
    assert!(!dump.text().contains("sched_yield"));
    assert!(!output.exists());
}

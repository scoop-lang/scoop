//! Compile the platform's actual core, including ordinary non-generic bodies.
use super::*;
use scoop_target_data::WASM32_GC;

#[path = "../../../../../../tests/support/wasm_engines.rs"]
mod wasm_engines;
use wasm_engines::run_engines;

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

    let source = temp.path().join("counter.scoop");
    std::fs::write(
        &source,
        r#"
        private class Counter(val count: Long)
        private fun readCount(counter: Counter): Long = counter.count
        fun main(): Int {
            val counter = Counter(40L)
            var delta = 1L
            @Unsafe {
                val p = addressOf(delta)
                p.store(2L)
                val value = readCount(counter) + p.load()
                println(value)
                return value.toInt()
            }
        }
    "#,
    )
    .unwrap();
    let app = temp.path().join("counter.slib");
    SingleConeBuildRequest::new_selected(
        CurrentConeInput::SingleFile {
            source: scoop_manifest::SingleFileLocator::from_path(&source).unwrap(),
        },
        ExplicitDependencyInputs::new(vec![], vec![]),
        TrustedCoreInput::Artifact(HostArtifactLocator::new(&output).unwrap()),
        crate::request::target::SelectedTarget::WasmGc(WASM32_GC),
        SlibOutputDestination::new(&app).unwrap().into(),
        DiagnosticOutputPolicy::Human,
        StageDumpPolicy::None,
    )
    .unwrap()
    .build_and_publish()
    .unwrap_or_else(|error| panic!("{error}"));
    let file = scoop_slib::ArtifactFile::open(&app, WASM32_GC).unwrap();
    let app = DecodedSlibEnvelope::from_artifact(&file)
        .unwrap()
        .wasm()
        .unwrap()
        .wasm_members()
        .unwrap();
    let entry = app.interface.entry.unwrap();
    let bytes = scoop_codegen_wasm::assemble(&[app, members], entry).unwrap();
    wasmparser::Validator::new().validate_all(&bytes).unwrap();
    run_engines(
        &bytes,
        r#"
        const module_ = new WebAssembly.Module(bytes);
        let stdout = "", stderr = "";
        const {exports: {scoop_main, memory}} = new WebAssembly.Instance(module_, {
            scoop_host: {
                write(stream, ptr, length) {
                    const s = String.fromCharCode(...new Uint8Array(memory.buffer, ptr, length));
                    if (stream === 1) stdout += s;
                    else stderr += s;
                },
                flush() {}
            }
        });
        const code = scoop_main();
        if (code !== 42 || stdout !== "42\n" || stderr !== "")
            throw Error("got " + code + " / " + stdout + " err=" + stderr);
    "#,
    );
}

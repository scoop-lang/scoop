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
        private fun first(): Long {
            println("init")
            return 40L
        }
        private val start = first()
        fun main(args: Array<String>): Int {
            if (args[0] != "app" || args[1] != "中" || args[2] != "") { return 3 }
            val counter = Counter(start)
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
    let root = scoop_slib::ArtifactFile::open(&app, WASM32_GC).unwrap();
    let closure = scoop_slib::read_wasm_program(&root, &[&file], WASM32_GC).unwrap();
    assert_eq!(closure.members[0].cone, ConeIdentity::CORE);
    let bytes = scoop_codegen_wasm::assemble(&closure.members, closure.entry).unwrap();
    wasmparser::Validator::new().validate_all(&bytes).unwrap();
    run_engines(
        &bytes,
        r#"
        const module_ = new WebAssembly.Module(bytes);
        function run(invalid) {
            let stdout = "", stderr = "", flushed = [];
            const args = [[97,112,112],[228,184,173],[]];
            if (invalid) args[1] = [255];
            const {exports: {scoop_main, memory}} = new WebAssembly.Instance(module_, {
                scoop_host: {
                    write(stream, ptr, length) {
                        const s = String.fromCharCode(...new Uint8Array(memory.buffer, ptr, length));
                        if (stream === 1) stdout += s;
                        else stderr += s;
                    },
                    flush(stream) {flushed.push(stream);},
                    arg_count() {
                        if (stdout !== "init\n") throw Error("arguments before initialization");
                        return args.length;
                    },
                    arg_size(index) { return args[index].length; },
                    arg_read(index, ptr, n) {
                        if (args[index].length !== n) throw Error("wrong argument length");
                        new Uint8Array(memory.buffer,ptr,n).set(args[index]);
                    }
                }
            });
            if (stdout || stderr) throw Error("user code during instantiation");
            const code = scoop_main();
            if (flushed.slice(-2).join() !== "1,2") throw Error("missing flush");
            if (invalid) {
                if (code !== 1 || stdout !== "init\n" || !stderr.includes("invalid UTF-8 in argv[1]") ||
                    !stderr.includes("CharacterCodingException")) throw Error("invalid argv: " + code + stderr);
                return;
            }
            if (code !== 42 || stdout !== "init\n42\n" || stderr !== "")
                throw Error("got " + code + " / " + stdout + " err=" + stderr);
        }
        run(false);
        run(true);
    "#,
    );
}

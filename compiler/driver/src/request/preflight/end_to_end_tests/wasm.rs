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
        crate::request::target::SelectedTarget::WasmGc(WASM32_GC, Box::default()),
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
    let (members, _) = artifact.wasm_members().unwrap();
    assert_eq!(members.cone, ConeIdentity::CORE);
    assert!(!members.interface.definitions.is_empty());
    assert!(members.interface.entry.is_none());

    let source = temp.path().join("counter.scoop");
    std::fs::write(
        &source,
        r#"
        private class Counter(val count: Long) {
            var next: Counter? = None
        }
        private fun readCount(counter: Counter): Long = counter.next!!.count
        private fun first(): Counter {
            val counter = Counter(40L)
            counter.next = Some(counter)
            println("init")
            return counter
        }
        private val start = first()
        fun main(args: Array<String>): Int {
            try { return run(args) } catch (_: Throwable) { return 6 }
        }
        fun run(args: Array<String>): Int {
            if (args[0] != "app" || args[1] != "中" || args[2] != "") { return 3 }
            if (args[3] == "exit") {
                try {
                    exit(-7)
                } finally {
                    println("unexpected cleanup")
                }
            }
            if (args[3] != "a\u0000b") { return 4 }
            val counter = start
            if (counter !== counter.next!!) { return 5 }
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
        crate::request::target::SelectedTarget::WasmGc(WASM32_GC, Box::default()),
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
    let bytes = scoop_codegen_wasm::assemble(&closure.members, closure.entry)
        .unwrap()
        .module;
    wasmparser::Validator::new().validate_all(&bytes).unwrap();
    run_engines(
        &bytes,
        r#"
        const module_ = new WebAssembly.Module(bytes);
        function run(invalid) {
            let stdout = "", stderr = "", flushed = [];
            const args = [[97,112,112],[228,184,173],[],[97,0,98]];
            if (invalid) args[1] = [255];
            const {exports: {scoop_main, memory}} = new WebAssembly.Instance(module_, {
                scoop_host: {
                    write(stream, ptr, length) {
                        const s = String.fromCharCode(...new Uint8Array(memory.buffer, ptr, length));
                        if (stream === 1) stdout += s;
                        else stderr += s;
                    },
                    exit(code) { throw Error("unexpected exit " + code); },
                    flush(stream) {flushed.push(stream);},
                    arg_count() {
                        if (stdout !== "init\n") throw Error("arguments before initialization");
                        if (typeof gc === "function") gc();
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
    let host = include_str!("../../../../../../runtime/wasm/host.mjs").replace("\nexport ", "\n");
    let tests = r#"
        const module_ = new WebAssembly.Module(bytes);
        function launch(arg, expected, output) {
            const argv = [[97,112,112],[228,184,173],[],arg].map(a=>new Uint8Array(a));
            let stdout = "";
            const result = runScoop(module_, {
                argv,
                write(fd, data) {
                    if (fd !== 1) throw Error("unexpected stderr");
                    stdout += String.fromCharCode(...data);
                    if (typeof gc === "function") gc();
                },
            });
            if (result !== expected || stdout !== output) throw Error(result + " / " + stdout);
        }
        launch([101,120,105,116], -7, "init\n");
        launch([97,0,98], 42, "init\n42\n");
    "#;
    run_engines(&bytes, &format!("{host}\n{tests}"));
}

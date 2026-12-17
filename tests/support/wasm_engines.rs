/// The compiler build and format tests need no installed engine. A dedicated
/// execution run supplies JS shells accepting a script on stdin.
pub fn run_engines(module: &[u8], test: &str) {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    if let Some(paths) = std::env::var_os("SCOOP_TEST_WASM_JS") {
        let script = format!("const bytes=new Uint8Array({module:?});\n{test}");
        for engine in std::env::split_paths(&paths) {
            eprintln!("Executing Wasm GC on {}", engine.display());
            let mut process = Command::new(&engine).stdin(Stdio::piped()).spawn().unwrap();
            process
                .stdin
                .take()
                .unwrap()
                .write_all(script.as_bytes())
                .unwrap();
            assert!(
                process.wait().unwrap().success(),
                "engine {}",
                engine.display()
            );
        }
    }
}

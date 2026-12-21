use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=LLVM_SYS_231_PREFIX");
    println!("cargo:rerun-if-changed=src/debug/records.cpp");
    println!("cargo:rerun-if-changed=src/statepoint/call_roots.cpp");
    println!("cargo:rerun-if-changed=src/statepoint/explicit.cpp");
    println!("cargo:rerun-if-changed=src/emission/metadata_object.cpp");
    println!("cargo:rerun-if-changed=src/emission/callable_object.cpp");
    println!("cargo:rerun-if-changed=src/profiling/llvm.cpp");
    let config = std::env::var_os("LLVM_SYS_231_PREFIX")
        .map(|prefix| PathBuf::from(prefix).join("bin/llvm-config"))
        .unwrap_or_else(|| PathBuf::from("llvm-config"));
    let version = Command::new(&config)
        .arg("--version")
        .output()
        .expect("LLVM 23.1 llvm-config is required; set LLVM_SYS_231_PREFIX");
    assert!(
        version.status.success() && version.stdout.starts_with(b"23.1."),
        "codegen bindings require LLVM 23.1 headers; set LLVM_SYS_231_PREFIX"
    );
    // The distribution SDK may contain only the host and 64-bit backends.
    // Never link calls to absent LLVMInitialize* symbols into the compiler.
    let targets = Command::new(&config)
        .arg("--targets-built")
        .output()
        .expect("llvm-config --targets-built");
    assert!(
        targets.status.success(),
        "llvm-config --targets-built failed"
    );
    let built = String::from_utf8(targets.stdout).expect("UTF-8 target names");
    for (target, flag) in [("ARM", "llvm_arm"), ("WebAssembly", "llvm_webassembly")] {
        println!("cargo:rustc-check-cfg=cfg({flag})");
        if built.split_ascii_whitespace().any(|name| name == target) {
            println!("cargo:rustc-cfg={flag}");
        }
    }
    let output = Command::new(&config)
        .arg("--includedir")
        .output()
        .expect("LLVM 23.1 llvm-config is required");
    assert!(output.status.success(), "llvm-config --includedir failed");
    let include = String::from_utf8(output.stdout).expect("LLVM include directory is UTF-8");
    let rtti = Command::new(&config)
        .arg("--has-rtti")
        .output()
        .expect("LLVM 23.1 llvm-config is required");
    assert!(rtti.status.success(), "llvm-config --has-rtti failed");
    let mut build = cc::Build::new();
    build.cpp(true);
    if rtti.stdout.starts_with(b"NO") {
        let flag = if build.get_compiler().is_like_msvc() {
            "/GR-"
        } else {
            "-fno-rtti"
        };
        build.flag(flag);
    }
    build
        .std("c++17")
        .flag("-isystem")
        .flag(include.trim())
        .file("src/debug/records.cpp")
        .file("src/statepoint/call_roots.cpp")
        .file("src/statepoint/explicit.cpp")
        .file("src/emission/metadata_object.cpp")
        .file("src/emission/callable_object.cpp")
        .file("src/profiling/llvm.cpp")
        .compile("scoop_llvm_bindings");
}

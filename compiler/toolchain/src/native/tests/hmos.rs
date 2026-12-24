use super::*;
use object::{Object, ObjectSymbol};

#[test]
#[ignore = "requires SCOOP_HMOS_NATIVE_SYSROOT and host LLVM 23"]
fn preprocessed_cxx_builds_ohos_objects_with_strict_warnings() {
    let target = ResolvedTargetProfile::resolve_with(
        crate::mobile_sdk::TARGET,
        &crate::CToolchainOptions {
            native_sysroot: Some(
                std::env::var_os("SCOOP_HMOS_NATIVE_SYSROOT")
                    .expect("OHOS native SDK sysroot")
                    .into(),
            ),
            ..Default::default()
        },
    )
    .unwrap();
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::write(
        root.join("Cone.toml"),
        r#"schema = 1
[cone]
group = "test"
name = "hmos-cxx"
version = "1.0.0"
kind = "library"
[native]
cxx = true
cxx_flags = ["-Wall", "-Wextra", "-Werror"]
[[native.sources]]
path = "native.cpp"
"#,
    )
    .unwrap();
    std::fs::write(
        root.join("native.cpp"),
        r#"
#include <string>
#include <vector>
#if !defined(__OHOS__) || !defined(__aarch64__)
#error incorrect target
#endif
extern "C" int hmos_native_answer() {
    return static_cast<int>(std::vector<std::string>{"OHOS"}[0].size());
}
"#,
    )
    .unwrap();
    let manifest = load_cone_manifest(&ManifestRootLocator::cone_directory(root)).unwrap();
    let compiler = NativeToolchain::resolve(target.c_bridge_toolchain(), &manifest).unwrap();
    let prepared = compiler
        .prepare(
            &manifest,
            OptimizationMode::Release,
            &crate::development_runtime_root(),
            root,
        )
        .unwrap();
    let output = root.join("native.o");
    compile_native_source(
        &prepared.units()[0],
        manifest.parsed().semantic().native(),
        &compiler,
        OptimizationMode::Release,
        &output,
    )
    .unwrap();
    let bytes = std::fs::read(output).unwrap();
    let object = object::File::parse(bytes.as_slice()).unwrap();
    assert_eq!(object.architecture(), object::Architecture::Aarch64);
    assert_eq!(object.kind(), object::ObjectKind::Relocatable);
    assert!(
        object
            .symbol_by_name("hmos_native_answer")
            .unwrap()
            .is_definition()
    );
}

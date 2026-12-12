use super::*;
use crate::native_input::{NativeContent, NativeFileKind};
use std::process::Command;

#[test]
fn absolute_load_alias_binds_the_actual_single_dylib_provider() {
    check_load_alias(None);
}

#[test]
fn rpath_load_alias_binds_the_actual_single_dylib_provider() {
    check_load_alias(Some("@rpath"));
}

#[test]
fn loader_path_alias_binds_the_actual_single_dylib_provider() {
    check_load_alias(Some("@loader_path"));
}

fn check_load_alias(prefix: Option<&str>) {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let profile =
        ValidatedFinalLinkProfile::resolve(scoop_toolchain::host_target_triple().unwrap()).unwrap();
    let child = root.join("canonical.dylib");
    let alias = root.join("published.dylib");
    let load_name = prefix.map_or_else(
        || alias.to_string_lossy().into_owned(),
        |prefix| format!("{prefix}/published.dylib"),
    );
    let parent = root.join("parent.dylib");
    std::fs::write(root.join("child.c"), "int child(void) { return 42; }\n").unwrap();
    std::fs::write(
        root.join("parent.c"),
        "extern int child(void); int parent(void) { return child(); }\n",
    )
    .unwrap();
    compile_dylib(&root.join("child.c"), &child, &[]);
    std::os::unix::fs::symlink(&child, &alias).unwrap();
    compile_dylib(&root.join("parent.c"), &parent, &[&child]);
    let output = Command::new("install_name_tool")
        .arg("-change")
        .arg(&child)
        .arg(&load_name)
        .arg(&parent)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    if prefix == Some("@rpath") {
        let output = Command::new("install_name_tool")
            .arg("-add_rpath")
            .arg(root)
            .arg(&parent)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    // The normal loader accepts the published path without rewriting the
    // child's LC_ID_DYLIB or hiding any source or build input.
    std::fs::write(
        root.join("main.c"),
        "extern int parent(void); int main(void) { return parent() != 42; }\n",
    )
    .unwrap();
    let output = Command::new("xcrun")
        .args(["clang", "-mmacosx-version-min=15.0"])
        .arg(root.join("main.c"))
        .arg(&parent)
        .arg("-o")
        .arg(root.join("program"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        Command::new(root.join("program"))
            .status()
            .unwrap()
            .success()
    );

    let file =
        crate::native_input::locate::read(&parent, NativeFileKind::Dylib, &profile, false).unwrap();
    let NativeContent::Dynamic(records) = file.content else {
        panic!("parent is a dylib");
    };
    let parent = records[0].clone();
    let index = parent
        .dependencies
        .iter()
        .position(|edge| edge.name == load_name)
        .unwrap();
    let mut native = NativeInputs::default();
    let mut graph = DynamicInputs::read(&mut native, &[], &profile).unwrap();
    graph.providers.insert(parent.id, parent.clone());
    graph.roots.insert(parent.id);
    graph
        .extend(&mut native, &[root.to_owned()], &profile)
        .unwrap();
    let LoadTarget::Provider(target) = graph.edges[&(parent.id, index)] else {
        panic!("absolute load resolves to its provider");
    };
    assert_eq!(
        graph.providers[&target].declared_install_name,
        child.to_string_lossy()
    );
    assert!(native.observed_paths.iter().any(|path| path == &alias));
}

fn compile_dylib(source: &Path, output: &Path, dependencies: &[&Path]) {
    let result = Command::new("xcrun")
        .args([
            "clang",
            "-dynamiclib",
            "-mmacosx-version-min=15.0",
            "-install_name",
        ])
        .arg(output)
        .arg(source)
        .args(dependencies)
        .arg("-o")
        .arg(output)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

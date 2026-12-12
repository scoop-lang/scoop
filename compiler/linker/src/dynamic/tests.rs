use super::*;
use scoop_identity::{
    CanonicalNativeLibraryName, NativeLibraryGrouping, NativeLibraryKind, NativeLinkRequirementId,
    NativeLinkRequirementKey,
};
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
    let root = &directory.path().join("libs");
    std::fs::create_dir(root).unwrap();
    let profile =
        ValidatedFinalLinkProfile::resolve(scoop_toolchain::host_target_triple().unwrap()).unwrap();
    let child = root.join("canonical.dylib");
    let alias = root.join("published.dylib");
    let load_name = prefix.map_or_else(
        || alias.to_string_lossy().into_owned(),
        |prefix| format!("{prefix}/published.dylib"),
    );
    let parent = root.join("libparent.dylib");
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
        // The parent's own search directory is valid but does not host the alias.
        let output = Command::new("install_name_tool")
            .arg("-add_rpath")
            .arg(directory.path())
            .arg(&parent)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let key = NativeLinkRequirementKey::for_target(
        profile.target().wire_id(),
        CanonicalNativeLibraryName::new("parent").unwrap(),
        NativeLibraryKind::Dynamic,
        NativeLibraryGrouping::Independent,
    );
    let requirement = NativeLinkRequirementId::from_key(&key).unwrap();
    let roots = [root.to_owned(), directory.path().to_owned()];
    let mut native = NativeInputs::read(
        BTreeMap::from([(requirement, (key, vec!["alias-test".to_owned()]))]),
        &roots,
        &profile,
        &[],
    )
    .unwrap();
    let mut graph = DynamicInputs::read(&mut native, &roots, &profile).unwrap();
    let binding = graph
        .candidates(
            &native,
            "_parent",
            Some(&native.libraries[&requirement].inputs),
        )
        .unwrap()
        .pop()
        .unwrap();
    let index = graph.providers[&binding.owner]
        .dependencies
        .iter()
        .position(|edge| edge.name == load_name)
        .unwrap();
    let target = graph.edges[&(binding.owner, index)].provider().unwrap();
    assert_eq!(
        graph.providers[&target].declared_install_name,
        child.to_string_lossy()
    );
    let canonical_root = root.canonicalize().unwrap();
    assert!(native.observed_paths.iter().any(|path| {
        path.file_name() == alias.file_name()
            && path.parent().unwrap().canonicalize().ok().as_ref() == Some(&canonical_root)
    }));
    graph
        .project(
            &BTreeMap::from([("_parent".into(), binding)]),
            &roots,
            &profile,
        )
        .unwrap();
    let expected =
        (prefix == Some("@rpath")).then(|| canonical_root.to_string_lossy().into_owned());
    assert_eq!(graph.rpaths, expected.into_iter().collect());

    std::fs::write(
        root.join("main.c"),
        "extern int parent(void); int main(void) { return parent() != 42; }\n",
    )
    .unwrap();
    let mut command = Command::new("xcrun");
    command.args(["clang", "-mmacosx-version-min=15.0"]);
    for path in &graph.rpaths {
        command.args(["-Xlinker", "-rpath", "-Xlinker"]).arg(path);
    }
    let output = command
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

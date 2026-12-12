use super::*;
use crate::native_input::NativeContent;
use scoop_identity::{
    CanonicalNativeLibraryName, NativeLibraryGrouping, NativeLibraryKind, NativeLinkRequirementId,
    NativeLinkRequirementKey,
};
use scoop_process::CommandExt;
use std::process::Command;

enum LoadPath {
    Absolute,
    Origin,
    Name,
}

#[test]
fn elf_load_aliases_preserve_the_actual_provider_and_versioned_imports() {
    for (path, soname) in [
        (LoadPath::Absolute, true),
        (LoadPath::Origin, true),
        (LoadPath::Name, true),
        (LoadPath::Name, false),
    ] {
        check_load_alias(path, soname, "SCOOP_ALIAS_1");
    }
}

#[test]
fn elf_load_aliases_still_reject_an_incompatible_symbol_version() {
    check_load_alias(LoadPath::Absolute, true, "SCOOP_ALIAS_2");
}

fn check_load_alias(path_kind: LoadPath, soname: bool, actual_version: &str) {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let triple = format!("{}-unknown-linux-gnu", std::env::consts::ARCH);
    let profile = ValidatedFinalLinkProfile::resolve(&triple).unwrap();
    let child = root.join("libcanonical.so.1");
    let alias = root.join("published.so");
    let stub = root.join("link-input.so");
    let parent = root.join("libparent.so");
    let program = root.join("program");
    let load_name = match path_kind {
        LoadPath::Absolute => alias.to_string_lossy().into_owned(),
        LoadPath::Origin => "$ORIGIN/published.so".to_owned(),
        LoadPath::Name => "published.so".to_owned(),
    };
    std::fs::write(root.join("child.c"), "int answer(void) { return 42; }\n").unwrap();
    for (name, version) in [
        ("actual.map", actual_version),
        ("link.map", "SCOOP_ALIAS_1"),
    ] {
        std::fs::write(
            root.join(name),
            format!("{version} {{ global: answer; local: *; }};\n"),
        )
        .unwrap();
    }
    compile_child(
        &profile,
        &root.join("child.c"),
        &root.join("actual.map"),
        &child,
        soname.then_some("libcanonical.so.1"),
    );
    std::os::unix::fs::symlink(&child, &alias).unwrap();
    // A normal link-only input names the published runtime path. Both inputs
    // and their sources remain present while the actual loader uses the alias.
    compile_child(
        &profile,
        &root.join("child.c"),
        &root.join("link.map"),
        &stub,
        Some(&load_name),
    );
    std::fs::write(
        root.join("parent.c"),
        "extern int answer(void); int parent(void) { return answer(); }\n",
    )
    .unwrap();
    checked(
        profile
            .startup_toolchain()
            .driver_command()
            .args(["-shared", "-fPIC", "-Wl,-z,defs", "-Wl,-rpath,$ORIGIN"])
            .arg(root.join("parent.c"))
            .arg(&stub)
            .arg("-o")
            .arg(&parent),
    );
    std::fs::write(
        root.join("main.c"),
        "extern int parent(void); int main(void) { return parent() != 42; }\n",
    )
    .unwrap();
    checked(
        profile
            .startup_toolchain()
            .driver_command()
            .arg(root.join("main.c"))
            .arg(&parent)
            .arg("-Wl,--allow-shlib-undefined")
            .arg("-o")
            .arg(&program),
    );
    let output = Command::new(&program).output().unwrap();
    if actual_version == "SCOOP_ALIAS_1" {
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    } else {
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("SCOOP_ALIAS_1"));
    }

    let key = NativeLinkRequirementKey::for_target(
        profile.target().wire_id(),
        CanonicalNativeLibraryName::new("parent").unwrap(),
        NativeLibraryKind::Dynamic,
        NativeLibraryGrouping::Independent,
    );
    let requirement = NativeLinkRequirementId::from_key(&key).unwrap();
    let roots = [root.to_owned()];
    let mut native = NativeInputs::read(
        BTreeMap::from([(requirement, (key, vec!["alias-test".to_owned()]))]),
        &roots,
        &profile,
        &[],
    )
    .unwrap();
    let parent_id = native.libraries[&requirement].inputs[0];
    let file = &native.files[&parent_id];
    let NativeContent::ElfDynamic(interface) = &file.content else {
        panic!("parent is an ELF DSO");
    };
    assert!(interface.needed.contains(&load_name));
    assert!(interface.symbols.imports.iter().any(|import| {
        import.name == "answer"
            && import.library.as_deref() == Some(load_name.as_str())
            && import.version.as_deref() == Some("SCOOP_ALIAS_1")
    }));
    let mut namespace = ElfNamespace::read(&mut native, &roots, &profile).unwrap();
    let edge = namespace.edges[&parent_id]
        .iter()
        .find(|edge| edge.name == load_name)
        .unwrap();
    let child_id = edge.provider;
    assert_eq!(namespace.providers[&child_id].name, "libcanonical.so.1");
    assert_eq!(namespace.providers[&child_id].locator, child);
    let NativeBinding::Elf(binding) = namespace
        .candidates("parent", Some(&[parent_id]), false)
        .pop()
        .unwrap()
    else {
        panic!("parent has an ELF binding");
    };
    namespace.bindings.insert("parent".to_owned(), binding);
    let result = namespace.project(&BTreeMap::new());
    if actual_version == "SCOOP_ALIAS_1" {
        result.unwrap();
        assert!(namespace.selected.contains(&child_id));
    } else {
        let error = result.unwrap_err();
        assert_eq!(error.code(), scoop_source::DiagnosticCode::E2308);
        assert!(error.to_string().contains("SCOOP_ALIAS_1"));
    }
}

fn compile_child(
    profile: &ValidatedFinalLinkProfile,
    source: &std::path::Path,
    versions: &std::path::Path,
    output: &std::path::Path,
    soname: Option<&str>,
) {
    let mut command = profile.startup_toolchain().driver_command();
    command
        .args(["-shared", "-fPIC"])
        .arg(format!("-Wl,--version-script={}", versions.display()));
    if let Some(soname) = soname {
        command.arg(format!("-Wl,-soname,{soname}"));
    }
    checked(command.arg(source).arg("-o").arg(output));
}

fn checked(command: &mut Command) {
    let output = command.scoop_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

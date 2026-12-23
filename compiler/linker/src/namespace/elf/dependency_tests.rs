use super::*;
use crate::native_input::NativeContent;
use scoop_identity::{
    CanonicalNativeLibraryName, NativeLibraryGrouping, NativeLibraryKind, NativeLinkRequirementId,
    NativeLinkRequirementKey,
};
use scoop_process::CommandExt;
use std::process::Command;

mod visibility;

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
    check_load_alias(LoadPath::Name, true, "SCOOP_ALIAS_2");
}

fn check_load_alias(path_kind: LoadPath, soname: bool, actual_version: &str) {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let triple = format!("{}-unknown-linux-gnu", std::env::consts::ARCH);
    let profile = ValidatedFinalLinkProfile::resolve(&triple).unwrap();
    let child = root.join("actual.so");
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
        Some(&root.join("actual.map")),
        &child,
        soname.then_some("libcanonical.so.1"),
    );
    std::os::unix::fs::symlink(&child, &alias).unwrap();
    // glibc expands $ORIGIN in DT_NEEDED but not in a matching VERNEED
    // filename. Use an unversioned import for the literal token. The bare
    // alias exercises version lookup with $ORIGIN in the parent's RUNPATH.
    let versioned = !matches!(path_kind, LoadPath::Origin);
    compile_child(
        &profile,
        &root.join("child.c"),
        versioned.then_some(root.join("link.map")).as_deref(),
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
            && import.library.as_deref() == versioned.then_some(load_name.as_str())
            && import.version.as_deref() == versioned.then_some("SCOOP_ALIAS_1")
    }));
    let mut namespace = ElfNamespace::read(&mut native, &roots, &profile).unwrap();
    let edge = namespace.edges[&parent_id]
        .iter()
        .find(|edge| edge.name == load_name)
        .unwrap();
    let child_id = edge.provider;
    let child_name = if soname {
        "libcanonical.so.1"
    } else {
        "actual.so"
    };
    assert_eq!(namespace.providers[&child_id].name, child_name);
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
    if actual_version != "SCOOP_ALIAS_1" {
        let error = result.unwrap_err();
        assert_eq!(error.code(), scoop_source::DiagnosticCode::E2308);
        assert!(error.to_string().contains("SCOOP_ALIAS_1"));
        // Check the rejection against the native loader with the same inputs.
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
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("SCOOP_ALIAS_1"));
        return;
    }
    result.unwrap();
    assert_eq!(namespace.load_order, [parent_id, child_id]);
    assert_eq!(namespace.link_inputs, [parent_id]);

    let ValidatedFinalLinkProfile::Linux(linux) = &profile else {
        panic!("expected a Linux link profile");
    };
    let scratch = root.join("link");
    let mut command = linux.command(&scratch, &program).unwrap();
    command.arg(root.join("main.c"));
    namespace
        .append_shared_inputs(
            &native,
            &scratch,
            &mut command,
            &namespace.link_inputs,
            false,
        )
        .unwrap();
    linux.append_system_libraries(&mut command);
    checked(&mut command);
    let bytes = std::fs::read(&program).unwrap();
    let executable = ElfFile64::parse(bytes.as_slice()).unwrap();
    let dynamic = crate::native_input::elf_dynamic::dynamic_strings(&executable).unwrap();
    assert!(dynamic.contains(&(elf::DT_NEEDED, "libparent.so".into())));
    assert!(!dynamic.contains(&(elf::DT_NEEDED, child_name.into())));
    checked(&mut Command::new(&program));
}

fn compile_child(
    profile: &ValidatedFinalLinkProfile,
    source: &std::path::Path,
    versions: Option<&std::path::Path>,
    output: &std::path::Path,
    soname: Option<&str>,
) {
    let mut command = profile.startup_toolchain().driver_command();
    command.args(["-shared", "-fPIC"]);
    if let Some(versions) = versions {
        command.arg(format!("-Wl,--version-script={}", versions.display()));
    }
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

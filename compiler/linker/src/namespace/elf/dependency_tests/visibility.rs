use super::*;
use crate::native_input::{NativeFileKind, NativeObjectId};
use crate::program::DefinitionOwner;
use std::path::Path;

fn libraries(
    profile: &ValidatedFinalLinkProfile,
    roots: &[PathBuf],
    names: &[&str],
    additional: &[&str],
) -> (NativeInputs, ElfNamespace) {
    let requirements = names
        .iter()
        .chain(additional)
        .map(|name| {
            let key = NativeLinkRequirementKey::for_target(
                profile.target().wire_id(),
                CanonicalNativeLibraryName::new(name).unwrap(),
                NativeLibraryKind::Dynamic,
                NativeLibraryGrouping::Independent,
            );
            (
                NativeLinkRequirementId::from_key(&key).unwrap(),
                (key, vec![name.to_string()]),
            )
        })
        .collect();
    let mut native = NativeInputs::read(requirements, roots, profile, &[]).unwrap();
    let mut namespace = ElfNamespace::read(&mut native, roots, profile).unwrap();
    for name in names {
        let candidates = namespace.candidates(name, None, false);
        let [NativeBinding::Elf(binding)] = candidates.as_slice() else {
            panic!("expected one shared provider for {name}");
        };
        namespace.import_requirements(binding);
        namespace.bindings.insert(name.to_string(), binding.clone());
    }
    (native, namespace)
}

fn object(
    profile: &ValidatedFinalLinkProfile,
    root: &Path,
    name: &str,
    source: &str,
) -> (NativeObjectId, crate::NativeObjectInfo) {
    let path = root.join(format!("{name}.c"));
    let output = root.join(format!("{name}.o"));
    std::fs::write(&path, source).unwrap();
    checked(
        &mut profile
            .startup_toolchain()
            .object_compilation_command(&path, &output),
    );
    let bytes = std::fs::read(output).unwrap();
    let id = NativeInputId::from_bytes(&bytes, NativeFileKind::Object, profile).unwrap();
    let index =
        crate::NativeObjectInfo::read_with_toolchain(&bytes, profile.startup_toolchain().profile())
            .unwrap();
    (NativeObjectId::Direct(id), index)
}

#[test]
fn indirect_import_cannot_use_a_definition_localized_by_a_reference() {
    let triple = format!("{}-unknown-linux-gnu", std::env::consts::ARCH);
    let profile = ValidatedFinalLinkProfile::resolve(&triple).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let child = root.join("child.c");
    std::fs::write(
        &child,
        "extern int callback(void); int child(void) { return callback(); }",
    )
    .unwrap();
    compile_child(
        &profile,
        &child,
        None,
        &root.join("libchild.so"),
        Some("libchild.so"),
    );
    let parent = root.join("parent.c");
    std::fs::write(
        &parent,
        "extern int child(void); int parent(void) { return child(); }",
    )
    .unwrap();
    checked(
        profile
            .startup_toolchain()
            .driver_command()
            .args(["-shared", "-fPIC", "-Wl,-rpath,$ORIGIN"])
            .arg(&parent)
            .arg(root.join("libchild.so"))
            .arg("-o")
            .arg(root.join("libparent.so")),
    );

    let (id, public) = object(
        &profile,
        root,
        "public",
        "int callback(void) { return 11; }",
    );
    let definitions = BTreeMap::from([("callback".to_owned(), DefinitionOwner::Native(id))]);
    let (_, mut visible) = libraries(&profile, &[root.to_owned()], &["parent"], &[]);
    visible.include_object(&public);
    visible.project(&definitions).unwrap();
    assert!(visible.program_exports.contains("callback"));

    let (_, reference) = object(
        &profile,
        root,
        "reference",
        r#"extern int callback(void) __attribute__((visibility("hidden")));
           int helper(void) { return callback(); }"#,
    );
    let (_, mut private) = libraries(&profile, &[root.to_owned()], &["parent"], &[]);
    private.include_object(&public);
    private.include_object(&reference);
    let err = private.project(&definitions).unwrap_err();
    assert_eq!(err.code(), scoop_source::DiagnosticCode::E2308);
    assert!(err.to_string().contains("callback"));
    assert!(private.program_exports.is_empty());
}

#[test]
fn identical_origin_dependencies_resolve_in_each_parent_and_stay_indirect() {
    let triple = format!("{}-unknown-linux-gnu", std::env::consts::ARCH);
    let profile = ValidatedFinalLinkProfile::resolve(&triple).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut roots = Vec::new();
    for (name, value) in [("left", 7), ("right", 9)] {
        let path = root.join(name);
        std::fs::create_dir(&path).unwrap();
        let child = path.join("child.c");
        std::fs::write(
            &child,
            format!("int {name}_value(void) {{ return {value}; }}"),
        )
        .unwrap();
        compile_child(
            &profile,
            &child,
            None,
            &path.join("published.so"),
            Some(&format!("lib{name}_internal.so")),
        );
        let stub = path.join("stub.so");
        compile_child(&profile, &child, None, &stub, Some("$ORIGIN/published.so"));
        let source = path.join("parent.c");
        std::fs::write(
            &source,
            format!("extern int {name}_value(void); int {name}(void) {{ return {name}_value(); }}"),
        )
        .unwrap();
        checked(
            profile
                .startup_toolchain()
                .driver_command()
                .args(["-shared", "-fPIC", "-Wl,-z,defs"])
                .arg(format!("-Wl,-soname,lib{name}.so"))
                .arg(source)
                .arg(stub)
                .arg("-o")
                .arg(path.join(format!("lib{name}.so"))),
        );
        roots.push(path);
    }
    let (native, mut namespace) = libraries(&profile, &roots, &["left", "right"], &[]);
    let (id, local) = object(
        &profile,
        root,
        "main",
        r#"
        extern int left(void), right(void);
        __attribute__((visibility("hidden"))) int right_value(void) { return 30; }
        int main(void) { return left() != 7 || right() != 9 || right_value() != 30; }
    "#,
    );
    namespace.include_object(&local);
    namespace
        .project(&BTreeMap::from([(
            "right_value".to_owned(),
            DefinitionOwner::Native(id),
        )]))
        .unwrap();
    assert_eq!(namespace.load_order.len(), 4);
    assert_eq!(namespace.link_inputs.len(), 2);
    assert!(namespace.program_exports.is_empty());
    let program = link(&profile, root, &native, &namespace);
    let bytes = std::fs::read(&program).unwrap();
    let elf: ElfFile64<'_> = ElfFile64::parse(bytes.as_slice()).unwrap();
    let tags = crate::native_input::elf_dynamic::dynamic_strings(&elf).unwrap();
    for name in ["libleft.so", "libright.so"] {
        assert!(tags.contains(&(elf::DT_NEEDED, name.into())));
    }
    assert!(
        tags.iter()
            .all(|(_, name)| !name.contains("internal") && !name.contains("scratch"))
    );
    checked(&mut Command::new(program));
}

fn link(
    profile: &ValidatedFinalLinkProfile,
    root: &Path,
    native: &NativeInputs,
    namespace: &ElfNamespace,
) -> PathBuf {
    let ValidatedFinalLinkProfile::Linux(linux) = profile else {
        unreachable!()
    };
    let scratch = root.join("scratch:build");
    let program = root.join("program");
    let mut command = linux.command(&scratch, &program).unwrap();
    command.arg(root.join("main.o"));
    namespace
        .append_shared_inputs(
            native,
            &scratch,
            &mut command,
            &namespace.link_inputs,
            false,
        )
        .unwrap();
    linux.append_system_libraries(&mut command);
    checked(&mut command);
    program
}

#[test]
fn explicit_supplements_follow_only_the_importing_libraries() {
    let triple = format!("{}-unknown-linux-gnu", std::env::consts::ARCH);
    let profile = ValidatedFinalLinkProfile::resolve(&triple).unwrap();
    let format = profile.target().native_object_format();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for (name, code) in [
        (
            "parent",
            "extern int callback(void); int parent(void) { return callback(); }",
        ),
        (
            "other",
            "extern int callback(void); int other(void) { return callback(); }",
        ),
        (
            "callbacks",
            "extern int next(void); int callback(void) { return next(); }",
        ),
        (
            "second",
            "extern int callback(void); int (*again)(void) = callback; int next(void) { return 9; }",
        ),
        ("conflict", "int callback(void) { return 30; }"),
    ] {
        let source = root.join(format!("{name}.c"));
        std::fs::write(&source, code).unwrap();
        let soname = format!("lib{name}.so");
        compile_child(&profile, &source, None, &root.join(&soname), Some(&soname));
    }
    let (id, local) = object(
        &profile,
        root,
        "main",
        r#"
        extern int parent(void), other(void);
        __attribute__((visibility("hidden"))) int callback(void) { return 5; }
        __attribute__((visibility("hidden"))) int next(void) { return 7; }
        int main(void) {
            return callback() != 5 || next() != 7 || parent() != 9 || other() != 9;
        }
    "#,
    );
    let definitions = BTreeMap::from([
        ("callback".to_owned(), DefinitionOwner::Native(id)),
        ("next".to_owned(), DefinitionOwner::Native(id)),
    ]);
    let roots = [root.to_owned()];
    let (native, mut namespace) = libraries(
        &profile,
        &roots,
        &["parent", "other"],
        &["callbacks", "second"],
    );
    namespace.include_object(&local);
    let mut supplements = BTreeMap::new();
    // Duplicate requests coalesce and a back edge must not restart selection.
    for (symbol, dependency) in [("callback", "next"), ("next", "callback")] {
        let imports = namespace
            .supplement_private_imports(&definitions, &mut supplements, format)
            .unwrap();
        assert_eq!(
            imports,
            BTreeMap::from([(symbol.to_owned(), vec![dependency.to_owned()])])
        );
    }
    assert!(
        namespace
            .supplement_private_imports(&definitions, &mut supplements, format)
            .unwrap()
            .is_empty()
    );
    assert_eq!(supplements.len(), 2);
    namespace.bindings.extend(supplements);
    namespace.project(&definitions).unwrap();
    assert!(namespace.program_exports.is_empty());
    assert_eq!(namespace.shared_library("callback"), None);
    assert_eq!(namespace.shared_library("next"), None);
    for name in ["parent", "other"] {
        let module = BTreeSet::from([namespace.shared_library(name).unwrap()]);
        assert_eq!(namespace.module_libraries(&module).len(), 3);
    }
    checked(&mut Command::new(link(&profile, root, &native, &namespace)));

    let (_, mut conflicting) = libraries(&profile, &roots, &["parent"], &["callbacks", "conflict"]);
    conflicting.include_object(&local);
    let err = conflicting
        .supplement_private_imports(&definitions, &mut BTreeMap::new(), format)
        .unwrap_err();
    assert_eq!(err.code(), scoop_source::DiagnosticCode::E2306);
    assert!(err.to_string().contains("callback"));
}

use super::*;

#[test]
fn linux_final_profiles_link_and_run_with_the_selected_libc_and_llvm_unwinder() {
    let [gnu, musl] = crate::linux_target::native_test_targets().map(|t| t.canonical());
    for (triple, compiler, mode, expected_mode) in [
        (gnu, None, None, LinkMode::Dynamic),
        (gnu, Some(PathBuf::from("clang")), None, LinkMode::Dynamic),
        (musl, None, None, LinkMode::Static),
        (musl, None, Some(LinkMode::Dynamic), LinkMode::Dynamic),
    ] {
        let target = ResolvedTargetProfile::resolve_with(
            triple,
            &CToolchainOptions {
                compiler,
                ..Default::default()
            },
        )
        .unwrap();
        let directory = tempfile::tempdir().unwrap();
        let unwind = directory.path().join("Scoop unwind #$$");
        let installed = crate::selected_unwind_prefix(target.lir_target(), None, None).unwrap();
        std::os::unix::fs::symlink(installed, &unwind).unwrap();
        let options = FinalLinkOptions {
            mode,
            unwind_prefix: Some(unwind.clone()),
            ..Default::default()
        };
        let profile = target.final_link_with(&options).unwrap();
        let ValidatedFinalLinkProfile::Linux(linux) = &profile else {
            panic!("expected Linux profile")
        };
        assert_eq!(linux.mode(), expected_mode);
        assert!(profile.system_provider().is_err());
        let source = directory.path().join("main.c");
        let object = directory.path().join("main.o");
        let source_text = format!(
            "#include <stdlib.h>\n#include <stdatomic.h>\n#define main unwind_main\n{}\n#undef main\n\
             static _Atomic unsigned count;\n\
             static void cleanup(void) {{ puts(\"C atexit passed\"); }}\n\
             int main(void) {{ if (atomic_fetch_add(&count, 1) || atexit(cleanup)) return 1;\n\
             return unwind_main(); }}\n",
            probe::SOURCE,
        );
        std::fs::write(&source, source_text).unwrap();
        probe::run(
            linux
                .startup
                .object_compilation_command(&source, &object)
                .args(["-funwind-tables", "-fno-omit-frame-pointer", "-I"])
                .arg(linux.unwind_prefix().unwrap().join("include")),
        )
        .unwrap();
        let binary = directory.path().join("program");
        let mut command = linux.command(directory.path(), &binary).unwrap();
        let depfile = directory.path().join("linked.d");
        command
            .args(["-Xlinker", "--dependency-file", "-Xlinker"])
            .arg(&depfile)
            .arg(object);
        linux.append_system_libraries(&mut command);
        assert_eq!(command.get_args().any(|arg| arg == "-ldl"), triple == gnu);
        probe::run(&mut command).unwrap();
        let inputs = probe::linker_libraries(&depfile, &binary).unwrap();
        for input in linux.elf_inputs().system_paths {
            assert!(
                inputs.contains(input),
                "system library {} was not opened by the real link: {inputs:?}",
                input.display()
            );
        }
        let archive = unwind.join("lib/libunwind.a");
        assert!(linux.elf_inputs().system_paths.contains(&archive));
        assert!(inputs.contains(&archive), "{inputs:?}");
        assert!(
            inputs.iter().all(|path| {
                let name = path.file_name().unwrap().to_string_lossy();
                !name.starts_with("libgcc_s") && !name.starts_with("libgcc_eh")
            }),
            "{inputs:?}"
        );
        let output = probe::run(&mut Command::new(binary)).unwrap();
        assert_eq!(
            output.stdout,
            b"LLVM unwinder and target libc passed\nC atexit passed\n"
        );
        assert_eq!(
            profile.fingerprint().unwrap(),
            target
                .final_link_with(&options)
                .unwrap()
                .fingerprint()
                .unwrap()
        );
    }
}

#[test]
fn linux_final_profiles_reject_missing_unwind_and_unsupported_link_modes() {
    let [gnu, musl] = crate::linux_target::native_test_targets().map(|t| t.canonical());
    let target = ResolvedTargetProfile::resolve(gnu).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let error = target
        .final_link_with(&FinalLinkOptions {
            unwind_prefix: Some(directory.path().to_owned()),
            ..Default::default()
        })
        .unwrap_err();
    assert!(
        error.to_string().contains("missing LLVM unwind archive"),
        "{error}"
    );
    let error = target
        .final_link_with(&FinalLinkOptions {
            mode: Some(LinkMode::Static),
            ..Default::default()
        })
        .unwrap_err();
    assert!(error.to_string().contains("glibc static"), "{error}");
    for triple in [gnu, musl] {
        let target = ResolvedTargetProfile::resolve(triple).unwrap();
        let error = target
            .final_link_with(&FinalLinkOptions {
                output_kind: FinalOutputKind::SharedLibrary,
                mode: Some(LinkMode::Static),
                ..Default::default()
            })
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("shared library output requires dynamic system libraries"),
            "{error}"
        );
    }
}

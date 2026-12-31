use super::*;
use crate::namespace::NativeNamespace;
use crate::native_input::{NativeContent, NativeInputs};
use crate::program::image::SelectedImage;
use crate::{NativeObjectInfo, NativeSymbolBinding, NativeSymbolKind};
use object::{Object, ObjectSection};
use scoop_identity::{
    CanonicalNativeLibraryName, NativeLibraryGrouping, NativeLibraryKind, NativeLinkRequirementId,
    NativeLinkRequirementKey,
};
use scoop_toolchain::{FinalLinkOptions, ValidatedRuntimeBuildProfile, WindowsFinalLinkProfile};
use std::collections::{BTreeMap, BTreeSet};
use std::process::{Command, Output};

fn tool(name: &str) -> PathBuf {
    std::env::var_os(name)
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("{name} is required for Windows linker validation"))
}

#[test]
fn windows_pe_imports_startup_unicode_and_pdb() {
    let directory = tempfile::Builder::new()
        .prefix("scoop COFF , 引数 ")
        .tempdir()
        .unwrap();
    let clang = tool("SCOOP_TEST_CLANG");
    let msvcrt = tool("SCOOP_TEST_MINGW_MSVCRT");
    let ucrt = tool("SCOOP_TEST_MINGW_UCRT");
    let cases = [
        (
            scoop_target_data::WINDOWS_X86_64_MSVC_UCRT,
            None,
            "SCOOP_TEST_UNWIND_MSVC",
            None,
        ),
        (
            scoop_target_data::WINDOWS_X86_64_MSVC_UCRT,
            None,
            "SCOOP_TEST_UNWIND_MSVC",
            Some(tool("SCOOP_TEST_MSVC_LINK")),
        ),
        (
            scoop_target_data::WINDOWS_X86_64_MINGW_MSVCRT,
            msvcrt.parent().and_then(Path::parent),
            "SCOOP_TEST_UNWIND_MSVCRT",
            None,
        ),
        (
            scoop_target_data::WINDOWS_X86_64_MINGW_UCRT,
            ucrt.parent().and_then(Path::parent),
            "SCOOP_TEST_UNWIND_UCRT",
            None,
        ),
    ];
    for (index, (target, prefix, unwind, linker)) in cases.into_iter().enumerate() {
        let startup = scoop_toolchain::resolve_windows_c_toolchain(target, &clang, prefix).unwrap();
        let profile = ValidatedFinalLinkProfile::Windows(
            WindowsFinalLinkProfile::resolve(
                startup,
                &FinalLinkOptions {
                    sysroot: Some(directory.path().to_owned()),
                    unwind_prefix: Some(tool(unwind)),
                    linker,
                    ..Default::default()
                },
                None,
            )
            .unwrap(),
        );
        let scratch = directory.path().join(index.to_string());
        std::fs::create_dir_all(&scratch).unwrap();
        validate_objects(&profile, &scratch);
        validate_pe(&profile, &scratch);
    }
}

fn validate_objects(profile: &ValidatedFinalLinkProfile, scratch: &Path) {
    let source = scratch.join("ordinary.c");
    let object = scratch.join("ordinary.obj");
    std::fs::write(&source, include_str!("windows_tests/ordinary.c")).unwrap();
    checked(
        profile
            .startup_toolchain()
            .object_compilation_command(&source, &object)
            .args(["-fcommon", "-Wall", "-Wextra", "-Werror"]),
    );
    let info = NativeObjectInfo::read_with_toolchain(
        &std::fs::read(&object).unwrap(),
        profile.startup_toolchain().profile(),
    )
    .unwrap();
    assert_eq!(
        info.definitions["common"].binding,
        NativeSymbolBinding::Common
    );
    assert_eq!(
        info.definitions["merged"].binding,
        NativeSymbolBinding::Weak
    );
    assert_eq!(
        info.definitions["function"].kind,
        NativeSymbolKind::Function
    );
    assert_eq!(info.definitions["tls"].kind, NativeSymbolKind::ThreadLocal);
    assert!(info.definitions["readonly"].read_only);
    assert!(info.requirements.contains("missing"));
    let bitcode = scratch.join("lto.obj");
    checked(
        profile
            .startup_toolchain()
            .object_compilation_command(&source, &bitcode)
            .arg("-flto"),
    );
    assert!(
        NativeObjectInfo::read_with_toolchain(
            &std::fs::read(bitcode).unwrap(),
            profile.startup_toolchain().profile()
        )
        .unwrap_err()
        .0
        .contains("ordinary COFF object required for the selected target")
    );
}

fn validate_pe(profile: &ValidatedFinalLinkProfile, scratch: &Path) {
    let ValidatedFinalLinkProfile::Windows(windows) = profile else {
        unreachable!()
    };
    let provider_source = scratch.join("provider.c");
    let provider_object = scratch.join("provider.obj");
    std::fs::write(&provider_source, "__declspec(dllexport) int imported_data = 17;\n__declspec(dllexport) int imported_function(int value) { return value + imported_data; }\n").unwrap();
    checked(
        &mut profile
            .startup_toolchain()
            .object_compilation_command(&provider_source, &provider_object),
    );
    let dll = scratch.join("provider.dll");
    let library = scratch.join("provider.lib");
    let mut command = if windows.microsoft() {
        let mut command = Command::new(windows.linker_driver());
        command
            .args(["/nologo", "/dll"])
            .arg(format!("/out:{}", dll.display()))
            .arg(format!("/implib:{}", library.display()));
        for directory in windows.library_search_paths() {
            command.arg(format!("/libpath:{}", directory.display()));
        }
        command
    } else {
        let compiler = tool(
            if profile.target().id() == scoop_target_data::WINDOWS_X86_64_MINGW_MSVCRT_ID {
                "SCOOP_TEST_MINGW_MSVCRT"
            } else {
                "SCOOP_TEST_MINGW_UCRT"
            },
        );
        let mut command = profile.startup_toolchain().driver_command_with(&compiler);
        command
            .args([
                "-shared",
                "-fuse-ld=lld",
                "-rtlib=compiler-rt",
                "-unwindlib=none",
            ])
            .arg("-o")
            .arg(&dll);
        windows.linker_arg(&mut command, format!("--out-implib={}", library.display()));
        command
    };
    command.arg(&provider_object);
    checked(&mut command);
    let static_source = scratch.join("static.c");
    let static_object = scratch.join("static.obj");
    std::fs::write(
        &static_source,
        "int static_function(int value) { return value + 3; }\n",
    )
    .unwrap();
    checked(
        &mut profile
            .startup_toolchain()
            .object_compilation_command(&static_source, &static_object),
    );
    checked(
        Command::new(tool("SCOOP_TEST_CLANG").with_file_name("llvm-ar.exe"))
            .arg("rcs")
            .arg(scratch.join("libprovider.a"))
            .arg(&static_object)
            .arg(scratch.join("ordinary.obj")),
    );
    let key = NativeLinkRequirementKey::for_target(
        profile.target().wire_id(),
        CanonicalNativeLibraryName::new("provider").unwrap(),
        NativeLibraryKind::Dynamic,
        NativeLibraryGrouping::Independent,
    );
    let id = NativeLinkRequirementId::from_key(&key).unwrap();
    let static_key = NativeLinkRequirementKey::for_target(
        profile.target().wire_id(),
        CanonicalNativeLibraryName::new("provider").unwrap(),
        NativeLibraryKind::StaticArchive,
        NativeLibraryGrouping::Independent,
    );
    let static_id = NativeLinkRequirementId::from_key(&static_key).unwrap();
    // Rust staticlibs bundle their ordinary definitions and raw-dylib imports.
    let bundled = scratch.join("libbundled.a");
    let exports = scratch.join("provider.def");
    std::fs::write(
        &exports,
        "LIBRARY provider.dll\nEXPORTS\nimported_function\nimported_data DATA\n",
    )
    .unwrap();
    checked(
        Command::new(tool("SCOOP_TEST_GNU_DLLTOOL"))
            .current_dir(scratch)
            .args(["--machine", "i386:x86-64", "--input-def"])
            .arg("provider.def")
            .arg("--output-lib")
            .arg("libbundled.a"),
    );
    let initializer_source = scratch.join("selected initializer.c");
    let initializer_object = scratch.join("selected initializer.obj");
    std::fs::write(
        &initializer_source,
        "extern int selected_archive_initializer;\n__attribute__((constructor)) static void initialize(void) { selected_archive_initializer = 29; }\n",
    )
    .unwrap();
    checked(
        &mut profile
            .startup_toolchain()
            .object_compilation_command(&initializer_source, &initializer_object),
    );
    checked(
        Command::new(tool("SCOOP_TEST_CLANG").with_file_name("llvm-ar.exe"))
            .arg("rcs")
            .arg(&bundled)
            .arg(&static_object)
            .arg(&initializer_object),
    );
    let bundled_key = NativeLinkRequirementKey::for_target(
        profile.target().wire_id(),
        CanonicalNativeLibraryName::new("bundled").unwrap(),
        NativeLibraryKind::StaticArchive,
        NativeLibraryGrouping::Independent,
    );
    let bundled_id = NativeLinkRequirementId::from_key(&bundled_key).unwrap();
    let mut native = NativeInputs::read(
        BTreeMap::from([
            (id, (key, vec!["PE import test".into()])),
            (static_id, (static_key, vec!["PE archive test".into()])),
            (
                bundled_id,
                (bundled_key, vec!["PE bundled imports test".into()]),
            ),
        ]),
        &[scratch.to_owned()],
        profile,
        &[],
    )
    .unwrap();
    let input = native.libraries[&id].inputs[0];
    let NativeContent::Archive(members) = &native.files[&input].content else {
        panic!("import archive expected")
    };
    assert!(members.iter().any(|member| member.import().is_some()));
    assert!(native.files[&input].objects().len() < members.len());
    let static_input = &native.files[&native.libraries[&static_id].inputs[0]];
    assert_eq!(static_input.objects().len(), 2);
    let bundled_input = native.libraries[&bundled_id].inputs[0];
    let bundled_file = &native.files[&bundled_input];
    assert!(bundled_file.candidate("imported_function").is_none());
    let selected =
        [&static_object, &initializer_object].map(|path| sha256(&std::fs::read(path).unwrap()));
    let objects: Vec<_> = bundled_file
        .objects()
        .into_iter()
        .filter(|(_, _, _, digest)| selected.contains(digest))
        .map(|(id, _, range, digest)| crate::program::InputObject {
            origin: crate::program::ObjectOrigin::Native(id),
            bytes: crate::program::ObjectBytes::Native {
                file: std::sync::Arc::clone(&bundled_file.bytes),
                range,
            },
            digest,
        })
        .collect();
    assert_eq!(objects.len(), 2);
    let mut namespace = NativeNamespace::read(&mut native, &[], profile).unwrap();
    for (symbol, kind) in [
        ("imported_function", NativeSymbolKind::Function),
        ("imported_data", NativeSymbolKind::Data),
        ("__imp_imported_function", NativeSymbolKind::Data),
        ("__imp_imported_data", NativeSymbolKind::Data),
    ] {
        let mut candidates = namespace
            .candidates(&native, symbol, Some(&[bundled_input]), false)
            .unwrap();
        assert_eq!(candidates.len(), 1, "{symbol}");
        let binding = candidates.pop().unwrap();
        assert_eq!(binding.definition().unwrap().kind, kind);
        namespace.bind(symbol.into(), binding).unwrap();
    }
    assert!(
        namespace
            .candidates(&native, "not_exported", Some(&[input]), false)
            .unwrap()
            .is_empty()
    );
    let images: Vec<_> = (0..2)
        .map(|index| SelectedImage {
            private: false,
            name: format!("scoop$test$image${index}"),
            coordinate: [
                b"test".to_vec(),
                format!("image{index}").into_bytes(),
                b"1".to_vec(),
            ],
            cone: [index + 1; 32],
            dependencies: Vec::new(),
            tables: Default::default(),
            traps: [
                (format!("scoop$test$bounds${index}"), b"bounds\0"),
                (format!("scoop$test$size${index}"), b"size\0"),
            ],
        })
        .collect();
    let mut inputs = ProgramInputs {
        runtime_position: objects.len(),
        objects,
        definitions: BTreeMap::new(),
        requirements: BTreeSet::new(),
        requirement_origins: BTreeMap::new(),
        namespace,
        target: profile.target(),
        target_os: scoop_target_data::TargetOs::Windows,
        images: images.iter().map(|image| image.name.clone()).collect(),
        final_images: images,
        selected: Default::default(),
        root: crate::program::ProgramEntry::Managed("scoop$test$root".into()),
        string_target: "scoop$test$String".into(),
        native,
        native_outputs: Vec::new(),
        windows_subsystem: scoop_identity::WindowsSubsystem::Console,
    };
    let startup =
        StartupObject::build(&inputs, None, profile, true, scratch).unwrap_or_else(|error| {
            let info = NativeObjectInfo::read_with_toolchain(
                &std::fs::read(scratch.join("startup-compiled.o")).unwrap(),
                profile.startup_toolchain().profile(),
            );
            panic!("{}: {error}; {info:?}", profile.canonical_triple());
        });
    let runtime = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime");
    let arguments = scratch.join("UTF-16 arguments.obj");
    compile_runtime(
        profile,
        &runtime.join("src/startup/windows_arguments.c"),
        &arguments,
        &runtime,
    );
    let mut runtime_objects = vec![arguments];
    for source in [
        "src/platform/image/pe.c",
        "src/image/ranges.c",
        "src/io.c",
        "src/process.c",
        "src/stack_trace/capture.c",
        "src/stack_trace/render.c",
        "src/stack_trace/windows.c",
        "src/stack_trace/windows_symbols.c",
    ] {
        let source = runtime.join(source);
        let object = scratch
            .join(source.file_stem().unwrap())
            .with_extension("obj");
        compile_runtime(profile, &source, &object, &runtime);
        runtime_objects.push(object);
    }
    let boundary_source = scratch.join("boundary.c");
    let boundary_object = scratch.join("边界 , 'quote'.obj");
    std::fs::write(&boundary_source, include_str!("windows_tests/boundary.c")).unwrap();
    compile_runtime(profile, &boundary_source, &boundary_object, &runtime);
    let executable = scratch.join("程序.exe");
    let pdb = scratch.join("公布 程序.exe.pdb");
    runtime_objects.push(boundary_object);
    let mut objects: Vec<_> = runtime_objects
        .iter()
        .map(|path| {
            let bytes = std::fs::read(path).unwrap();
            let digest = sha256(&bytes);
            let id = crate::native_input::NativeInputId::from_digest(
                digest,
                bytes.len() as u64,
                crate::native_input::NativeFileKind::Object,
                profile,
            )
            .unwrap();
            crate::program::InputObject {
                origin: crate::program::ObjectOrigin::Native(
                    crate::native_input::NativeObjectId::Direct(id),
                ),
                bytes: crate::program::ObjectBytes::File { path: path.clone() },
                digest,
            }
        })
        .collect();
    objects.append(&mut inputs.objects);
    inputs.objects = objects;
    let cache = scratch.join("object cache");
    let build_archives = || -> Result<Vec<PathBuf>, LinkError> {
        let (runtime, native) = inputs.objects.split_at(runtime_objects.len());
        let mut archives = archive::build(profile.target(), Some(&startup.bytes), runtime, &cache)?;
        archives.extend(archive::build(profile.target(), None, native, &cache)?);
        Ok(archives)
    };
    let archives = build_archives().unwrap();
    let traced = pe::link(
        windows,
        &inputs,
        &archives,
        &executable,
        Some(&pdb),
        false,
        None,
    )
    .unwrap();
    assert_eq!(archives.len(), 2);
    assert_ne!(archives[0].file_name(), archives[1].file_name());
    let members: usize = archives
        .iter()
        .map(|path| {
            let bytes = std::fs::read(path).unwrap();
            object::read::archive::ArchiveFile::parse(bytes.as_slice())
                .unwrap()
                .members()
                .count()
        })
        .sum();
    assert_eq!(members, inputs.objects.len() + 1);
    let modified = || {
        archives
            .iter()
            .map(|path| path.metadata().unwrap().modified().unwrap())
            .collect::<Vec<_>>()
    };
    let before = modified();
    // Publication uses extended paths for the Windows rename API. A cache
    // hit can retain the caller's short spelling of the temporary directory.
    let reused = build_archives().unwrap();
    assert_eq!(reused.len(), archives.len());
    for (path, original) in reused.iter().zip(&archives) {
        assert_eq!(path.canonicalize().unwrap(), *original);
    }
    assert_eq!(modified(), before);
    let cache = cache.canonicalize().unwrap();
    assert!(
        traced
            .iter()
            .all(|path| !path.canonicalize().unwrap().starts_with(&cache))
    );
    assert!(traced.iter().any(|path| {
        path.file_name()
            .is_some_and(|name| name == "ucrt.lib" || name == "libmsvcrt.a")
    }));
    let arguments = ["", "值🧪", "quoted \"value\"", "end\\"];
    let output = checked(Command::new(&executable).args(arguments));
    let binary_stdout = b"out:\n\r\x1a\0\xff";
    let binary_stderr = b"err:\n\r\x1a\0\xff";
    assert_eq!(
        output.stdout,
        [binary_stdout.as_slice(), b"atexit\n"].concat()
    );
    assert_eq!(output.stderr, binary_stderr);
    for (argument, code, native_exit, trap) in [
        ("--high-exit", 0x8ace_1357, true, false),
        ("--runtime-exit", 0x8ace_1357, false, false),
        ("--runtime-trap", 1, false, true),
    ] {
        let output = Command::new(&executable)
            .args(arguments)
            .arg(argument)
            .scoop_output()
            .unwrap();
        assert_eq!(output.status.code().map(|code| code as u32), Some(code));
        assert_eq!(
            output.stdout,
            [
                binary_stdout.as_slice(),
                if native_exit { b"atexit\n" } else { b"" }
            ]
            .concat(),
        );
        if trap {
            assert!(
                output
                    .stderr
                    .starts_with(&[binary_stderr.as_slice(), b"scoop: trap: test\n"].concat())
            );
            assert!(String::from_utf8_lossy(&output.stderr).contains("  at "));
        } else {
            assert_eq!(output.stderr, binary_stderr);
        }
    }
    let bytes = std::fs::read(executable).unwrap();
    let pe = object::File::parse(bytes.as_slice()).unwrap();
    assert_eq!(
        pe.pdb_info().unwrap().unwrap().path(),
        "公布 程序.exe.pdb".as_bytes()
    );
    assert!(
        std::fs::read(pdb)
            .unwrap()
            .starts_with(b"Microsoft C/C++ MSF 7.00")
    );
    let maps = pe.section_by_name(".rdata").unwrap();
    assert!(pe.section_by_name(".smap").is_none());
    assert!(
        maps.data()
            .unwrap()
            .windows(8)
            .any(|bytes| bytes == b"SCOOPMAP")
    );
    assert!(
        matches!(maps.flags(), object::SectionFlags::Coff { characteristics } if characteristics & object::pe::IMAGE_SCN_MEM_WRITE == 0)
    );
    assert!(
        pe.imports()
            .unwrap()
            .iter()
            .any(|import| import.library() == b"provider.dll" && import.name() == b"imported_data")
    );
}

fn compile_runtime(
    profile: &ValidatedFinalLinkProfile,
    source: &Path,
    object: &Path,
    runtime: &Path,
) {
    let ValidatedFinalLinkProfile::Windows(windows) = profile else {
        panic!("Windows validation requires the Windows link profile");
    };
    let runtime_profile = ValidatedRuntimeBuildProfile::for_target(profile.target()).unwrap();
    checked(
        profile
            .startup_toolchain()
            .object_compilation_command(source, object)
            .args(["-Wall", "-Wextra", "-Werror", "-g", "-gcodeview"])
            .args(runtime_profile.runtime_c_flags())
            .arg("-I")
            .arg(windows.unwind_prefix().join("include"))
            .arg("-I")
            .arg(runtime.join("include"))
            .arg("-I")
            .arg(runtime.join("src")),
    );
}

fn checked(command: &mut Command) -> Output {
    let output = command.scoop_output().unwrap();
    assert!(
        output.status.success(),
        "{command:?}: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

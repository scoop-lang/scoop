use super::*;
use std::process::Command;

// The macOS probe cross-compiles an x86-64 ELF. Linux uses its native GCC.
const AARCH64_ELF: bool = cfg!(all(target_os = "linux", target_arch = "aarch64"));
const TARGETS: [scoop_lir::TargetProfileId; 2] = if AARCH64_ELF {
    [
        scoop_target_data::LINUX_AARCH64_GNU_ID,
        scoop_target_data::LINUX_AARCH64_MUSL_ID,
    ]
} else {
    [
        scoop_target_data::LINUX_X86_64_GNU_ID,
        scoop_target_data::LINUX_X86_64_MUSL_ID,
    ]
};

fn compile(source: &str, extension: &str, extra: &[&str]) -> Vec<u8> {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join(format!("input.{extension}"));
    let output = directory.path().join("input.o");
    std::fs::write(&input, source).unwrap();
    let mut command = Command::new(if cfg!(target_os = "macos") {
        "clang"
    } else {
        "gcc"
    });
    if cfg!(target_os = "macos") {
        command.arg("--target=x86_64-unknown-linux-gnu");
    }
    let result = command
        .env("TMPDIR", directory.path())
        .args(["-fPIC", "-fno-common", "-g", "-c"])
        .args(extra)
        .arg(input)
        .arg("-o")
        .arg(&output)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    std::fs::read(output).unwrap()
}

#[test]
fn elf_native_objects_keep_tls_visibility_weakness_and_debug_relocations() {
    let bytes = compile(
        "_Thread_local long local_tls; extern _Thread_local long foreign_tls;\n\
         extern long foreign(void); const long read_only = 7; long data;\n\
         __attribute__((weak)) long weak_data;\n\
         long function(void) { return foreign() + local_tls + foreign_tls; }\n",
        "c",
        &[],
    );
    for target in TARGETS {
        let info = read(&bytes, target).unwrap();
        assert_eq!(
            info.definitions["local_tls"].kind,
            NativeSymbolKind::ThreadLocal
        );
        assert_eq!(
            info.definitions["function"].kind,
            NativeSymbolKind::Function
        );
        assert!(!info.definitions["data"].read_only);
        assert!(info.definitions["read_only"].read_only);
        assert_eq!(
            info.definitions["weak_data"].binding,
            NativeSymbolBinding::Weak
        );
        assert!(info.requirements.contains("foreign"));
        assert!(info.requirements.contains("foreign_tls"));
        if !AARCH64_ELF {
            assert!(info.requirements.contains("__tls_get_addr"));
        }
    }
}

#[test]
fn elf_local_visibility_survives_the_native_index() {
    let bytes = compile(
        r#"__attribute__((visibility("hidden"))) int local(void) { return 11; }
           __attribute__((visibility("protected"))) int visible(void) { return 22; }
           __attribute__((visibility("hidden"))) int storage;
           extern int hidden_ref(void) __attribute__((visibility("hidden")));
           extern int weak_ref(void) __attribute__((weak,visibility("hidden")));
           int use(void) { return hidden_ref() + (weak_ref ? weak_ref() : 0); }
           int other;"#,
        "c",
        &["-fcommon"],
    );
    let info = read(&bytes, TARGETS[0]).unwrap();
    assert!(info.elf_hidden.contains("local"));
    assert!(info.elf_hidden.contains("storage"));
    assert!(!info.elf_hidden.contains("visible"));
    assert!(!info.elf_hidden.contains("other"));
    assert!(info.elf_hidden.contains("hidden_ref"));
    assert!(info.requirements.contains("hidden_ref"));
    assert!(info.elf_hidden.contains("weak_ref"));
    assert!(!info.requirements.contains("weak_ref"));
    let bytes = scoop_wire::encode(&info).unwrap();
    let decoded: NativeObjectInfo = scoop_wire::decode_canonical(&bytes).unwrap();
    assert_eq!(decoded, info);
}

#[test]
fn elf_native_inputs_index_common_and_cpp_requirements() {
    let bytes = compile(
        "int tentative; extern void __cxa_throw(void); void f(void) { __cxa_throw(); }",
        "c",
        &["-fcommon"],
    );
    let info = read(&bytes, TARGETS[0]).unwrap();
    assert_eq!(
        info.definitions["tentative"].binding,
        NativeSymbolBinding::Common
    );
    assert!(info.requirements.contains("__cxa_throw"));
}

#[test]
fn elf_reader_rejects_a_different_machine() {
    let mut bytes = compile("int value;", "c", &[]);
    let other_machine = if AARCH64_ELF {
        elf::EM_X86_64
    } else {
        elf::EM_AARCH64
    };
    bytes[18..20].copy_from_slice(&other_machine.to_le_bytes());
    assert!(read(&bytes, TARGETS[0]).is_err());
}

#[test]
fn elf_native_inputs_index_libc_exit_cleanup() {
    let bytes = compile(
        "extern int __cxa_atexit(void (*)(void *), void *, void *);\n\
         extern void __cxa_finalize(void *);\n\
         static void cleanup(void *p) { (void)p; }\n\
         int register_cleanup(void) { return __cxa_atexit(cleanup, 0, 0); }\n\
         void finish_cleanup(void) { __cxa_finalize(0); }\n",
        "c",
        &[],
    );
    for target in TARGETS {
        let info = read(&bytes, target).unwrap();
        assert!(info.requirements.contains("__cxa_atexit"));
        assert!(info.requirements.contains("__cxa_finalize"));
    }
}

#[test]
fn elf_weak_imports_do_not_require_optional_hooks_or_data() {
    let bytes = compile(
        "extern int required(void);\n\
         extern int optional_hook(void) __attribute__((weak));\n\
         extern int optional_data __attribute__((weak));\n\
         int caller(void) { return required() + (optional_hook ? optional_hook() : 0)\n\
           + (&optional_data ? optional_data : 0); }\n",
        "c",
        &[],
    );
    let info = read(&bytes, TARGETS[0]).unwrap();
    assert!(info.requirements.contains("required"));
    assert!(!info.requirements.contains("optional_hook"));
    assert!(!info.requirements.contains("optional_data"));
    assert_eq!(info.definitions["caller"].kind, NativeSymbolKind::Function);
}

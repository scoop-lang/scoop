"""Check target-specific CRT imports and a portable registry-backed C FFI build."""

import os
import re
import subprocess
from pathlib import Path

from target_catalog import TARGETS, WINDOWS_TARGETS

MINGW_TARGETS = tuple(
    t for t in WINDOWS_TARGETS if TARGETS[t]["native_environment"].startswith("LlvmMingw")
)
PROBE_C = """#include <scoop_rt.h>
#include <stdint.h>
#ifdef _WIN32
#include <windows.h>
int32_t smoke_value(void) { return GetCurrentProcessId() ? 42 : 0; }
#else
int32_t smoke_value(void) { return 42; }
#endif
"""


def check_pe(sdk, target, binary):
    readobj = sdk / "libexec/llvm/bin" / ("llvm-readobj.exe" if os.name == "nt" else "llvm-readobj")
    imports = subprocess.check_output(
        [readobj, "--file-headers", "--coff-imports", binary], text=True
    )
    if "Machine: IMAGE_FILE_MACHINE_AMD64" not in imports or "Magic: 0x20B" not in imports:
        raise ValueError(f"Expected a PE32+ x64 image for {target}")
    dlls = {name.lower() for name in re.findall(r"^  Name: (.+)$", imports, re.M)}
    legacy = "msvcrt.dll" in dlls
    ucrt = any(name == "ucrtbase.dll" or name.startswith("api-ms-win-crt-") for name in dlls)
    if legacy == ucrt or legacy != (TARGETS[target]["native_environment"] == "LlvmMingwMsvcrt"):
        raise ValueError(f"{target} linked unexpected CRT imports: {sorted(dlls)}")
    print(f"Verified {binary.name}: x64 PE32+, {'MSVCRT' if legacy else 'UCRT'}", flush=True)


def run_probes(directory):
    for target in MINGW_TARGETS:
        binary = (directory / f"regex-{target}.exe").resolve()
        if subprocess.check_output([binary], text=True).strip() != "Scoop release smoke":
            raise ValueError(f"Unexpected result running {binary}")
        print(f"Ran {binary}", flush=True)


def registry_probe(sdk, work, targets, *, version):
    """Resolve both CRTs, fetch the locked native archives, then build offline."""
    sdk, work = Path(sdk).resolve(), Path(work).resolve()
    project = work / "regex"
    (project / "src").mkdir(parents=True, exist_ok=True)
    manifest = (
        'schema = 1\n[cone]\ngroup = "release.probe"\nname = "windows-ffi"\nversion = "0.1.0"\nkind = "executable"\n'
        "[dependencies]\n"
        f'"scoop:scoop.regex" = {{ version = "={version}", registry = "local" }}\n'
        '[[native.sources]]\npath = "probe.c"\n'
    )
    (project / "Cone.toml").write_text(manifest, encoding="utf-8")
    (project / "probe.c").write_text(PROBE_C, encoding="utf-8")
    (project / "src/main.scoop").write_text(
        "package release.probe\nimport scoop.regex.*\n"
        '@Extern(name = "smoke_value")\nprivate fun smokeValue(): Int !{}\n'
        "@Unsafe fun main() {\n    val value = smokeValue()\n"
        '    val matched = Regex("[a-z]+").use { re -> re.matches("scoop") }\n'
        '    if (value == 42 && matched) println("Scoop release smoke")\n}\n',
        encoding="utf-8",
    )
    pm = sdk / "bin" / ("scoop-pm.exe" if os.name == "nt" else "scoop-pm")
    driver = sdk / "bin" / ("sco.exe" if os.name == "nt" else "scoop")
    lock = project / "Cone.lock"
    common = ["--sysroot", sdk]
    cache = work / "packages"
    pm_cache = ["--package-cache-dir", cache]
    for target in targets:
        subprocess.run(
            [pm, "resolve", project, "--target", target, *common, *pm_cache],
            check=True,
            cwd=work,
        )
    original = lock.read_bytes()
    for target in targets:
        options = ["--target", target, *common]
        subprocess.run(
            [pm, "fetch", project, "--locked", *options, *pm_cache], check=True, cwd=work
        )
        exe = work / f"regex-{target}.exe"
        subprocess.run(
            [
                driver,
                "build",
                project,
                "--release",
                "--frozen",
                *options,
                "--package-cache",
                cache,
                "-o",
                exe,
            ],
            check=True,
            cwd=work,
        )
        check_pe(sdk, target, exe)
    if lock.read_bytes() != original:
        raise ValueError("Locked fetch or frozen build changed the registry lock")

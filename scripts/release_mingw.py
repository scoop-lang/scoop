"""Check target-specific CRT imports and a portable registry-backed C FFI build."""

import json
import os
import re
import shutil
import subprocess
import tomllib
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


def run_probes(directory, prefix=""):
    for target in MINGW_TARGETS:
        binary = (directory / f"{prefix}regex-{target}.exe").resolve()
        if subprocess.check_output([binary], text=True).strip() != "Scoop release smoke":
            raise ValueError(f"Unexpected result running {binary}")
        print(f"Ran {binary}", flush=True)


def registry_probe(sdk, work, targets, *, version, registry=None, locked=None):
    """Resolve once or consume another host's lock, then fetch and build without network."""
    sdk, work = Path(sdk).resolve(), Path(work).resolve()
    project = work / "regex"
    (project / "src").mkdir(parents=True, exist_ok=True)
    manifest = (
        'schema = 1\n[cone]\ngroup = "release.probe"\nname = "windows-ffi"\nversion = "0.1.0"\nkind = "executable"\n'
        '[dependencies]\n"scoop:scoop.core" = "0.1.0"\n"scoop:scoop.std" = "0.1.0"\n'
        f'"scoop:scoop.regex" = "={version}"\n'
        '[[native.sources]]\npath = "probe.c"\n'
    )
    if registry:
        manifest += f"[registry]\ndefault = {json.dumps(registry)}\n"
    (project / "Cone.toml").write_text(manifest, encoding="utf-8")
    (project / "probe.c").write_text(PROBE_C, encoding="utf-8")
    (project / "src/main.scoop").write_text(
        "package release.probe\nimport scoop.regex.*\n"
        '@Extern(name = "smoke_value")\nprivate fun smokeValue(): Int\n'
        "@Unsafe fun main() {\n    val value = smokeValue()\n"
        '    val matched = Regex("[a-z]+").use { re -> re.matches("scoop") }\n'
        '    if (value == 42 && matched) println("Scoop release smoke")\n}\n',
        encoding="utf-8",
    )
    pm = sdk / "bin" / ("scoop-pm.exe" if os.name == "nt" else "scoop-pm")
    driver = sdk / "bin" / ("sco.exe" if os.name == "nt" else "scoop")
    lock = project / "Cone.lock"
    if locked:
        shutil.copyfile(locked, lock)
    common = ["--sysroot", sdk]
    cache = work / "packages"
    pm_cache = ["--package-cache-dir", cache]
    if not locked:
        for target in targets:
            subprocess.run(
                [pm, "resolve", project, "--target", target, *common, *pm_cache],
                check=True,
                cwd=work,
            )
    original = lock.read_bytes()
    document = tomllib.loads(original.decode())
    if document["format"] != 2:
        raise ValueError("Expected a format 2 registry lock")
    sources = set()
    for target in targets:
        (resolution,) = (
            r
            for r in document["resolutions"]
            if r["target"] == target and r["purpose"] == "production" and r["root"] == "."
        )
        (source,) = (
            n["source"]
            for n in resolution["nodes"]
            if n["coordinate"] == f"scoop:scoop.regex:{version}"
        )
        sources.add((source["registry"], source["archive"], source["sha256"]))
        native = source["native"]
        if not native["archive"].endswith(f"/{target}.tar.zst") or len(native["sha256"]) != 64:
            raise ValueError(f"Bad PCRE2 archive binding for {target}")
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
    if len(sources) != 1 or lock.read_bytes() != original:
        raise ValueError("Expected one shared source and an unchanged cross-host lock")
    return lock

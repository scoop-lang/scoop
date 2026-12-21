#!/usr/bin/env python3
"""Build experimental mobile platform/graphics Cones and a Scoop native app."""

import argparse
import json
import os
import shlex
import shutil
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "scripts"))
from library_sources import cone_directories  # noqa: E402

SPIKE = Path(__file__).resolve().parent
TARGET = "aarch64-unknown-linux-musl"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sdk-root", required=True, type=Path)
    parser.add_argument("--llvm-prefix", required=True, type=Path)
    parser.add_argument("--base-work", required=True, type=Path)
    parser.add_argument("--work-dir", required=True, type=Path)
    args = parser.parse_args()
    work = args.work_dir.resolve()
    base = args.base_work.resolve()
    ndk = args.sdk_root.resolve() / "native"
    logs = work / "logs"
    logs.mkdir(parents=True, exist_ok=True)
    environment = dict(os.environ, LLVM_SYS_231_PREFIX=str(args.llvm_prefix.resolve()))

    def run(name, command):
        command = list(map(str, command))
        print(name, flush=True)
        with (logs / (name + ".log")).open("w") as log:
            log.write(shlex.join(command) + "\n")
            log.flush()
            subprocess.run(
                command, stdout=log, stderr=subprocess.STDOUT, env=environment, check=True
            )

    sysroot = work / "sysroot"
    libraries = sysroot / "lib" / TARGET
    libraries.mkdir(parents=True, exist_ok=True)
    for name in ("src", "vendor", "include"):
        link = sysroot / name
        if not link.exists():
            link.symlink_to(ROOT / "sysroot" / name, target_is_directory=True)
    for name in ("scoop.core", "scoop.std"):
        shutil.copy2(base / "sysroot/lib" / TARGET / (name + ".slib"), libraries / (name + ".slib"))

    def manifest(name, sources, native_sources=(), native_libraries=()):
        cone = work / "sources" / name
        cone.mkdir(parents=True, exist_ok=True)
        original = cone_directories()[name]
        data = tomllib.loads((original / "Cone.toml").read_text())
        for child in original.iterdir():
            if child.name == "Cone.toml":
                continue
            link = cone / child.name
            if not link.exists():
                link.symlink_to(child, target_is_directory=child.is_dir())
        probe = cone / "probe"
        if not probe.exists():
            probe.symlink_to(SPIKE / "graphics", target_is_directory=True)
        text = 'schema = 1\n[cone]\ngroup = "scoop"\n'
        text += f'name = "{name}"\nversion = "0.1.0"\nkind = "library"\n'
        text += "[dependencies]\n"
        for key, value in data["dependencies"].items():
            text += f"{json.dumps(key)} = {json.dumps(value)}\n"
        for source in sources:
            text += f"[[sources]]\npath = {json.dumps(source)}\n"
        for source in native_sources:
            text += f"[[native.sources]]\npath = {json.dumps(source)}\n"
        for library, kind in native_libraries:
            text += f'[[native.libraries]]\nname = "{library}"\nkind = "{kind}"\n'
        (cone / "Cone.toml").write_text(text)
        return cone

    platform_data = tomllib.loads((ROOT / "sysroot/libraries/base/src/scoop.platform/Cone.toml").read_text())
    platform_sources = [item["path"] for item in platform_data["sources"] if "when" not in item]
    platform_sources += [
        "platform/posix/" + name + ".scoop" for name in ("files", "temporary", "system_version")
    ]
    native_sources = []
    for item in platform_data["native"]["sources"]:
        systems = item.get("when", {}).get("os", ["ios"])
        if "ios" in systems and item["path"] != "native/ios_directories.m":
            native_sources.append(item["path"])
    native_sources.append("native/temporary_directory.c")
    platform = manifest("scoop.platform", platform_sources, native_sources)
    graphics = manifest(
        "scoop.graphics",
        [
            "src/geometry",
            "src/drawing",
            "src/native",
            "src/platform/linux/access.scoop",
            "probe/gles.scoop",
        ],
        native_libraries=[
            ("scoop_graphics_ohos", "static"),
            ("scoop_skia", "static"),
            ("c++_static", "static"),
            ("EGL", "dynamic"),
            ("GLESv3", "dynamic"),
            ("z", "dynamic"),
        ],
    )
    text = manifest(
        "scoop.graphics.text",
        ["src"],
        native_libraries=[("scoop_graphics_text_ohos", "static"), ("scoop_skia", "static")],
    )

    def build(name, source, output, extra=()):
        run(
            "build-" + name,
            [
                ROOT / "target/release/scoop",
                "build",
                source,
                "--release",
                "--target",
                TARGET,
                "--sysroot",
                sysroot,
                "--scoopc",
                ROOT / "target/release/scoopc",
                "--cc",
                base / "ohos-clang",
                "--native-sysroot",
                ndk / "sysroot",
                "--cache-dir",
                work / "cache",
                "--target-dir",
                work / "target" / name,
                "--lockfile",
                work / (name + ".lock"),
                "-o",
                output,
                *extra,
            ],
        )

    math = manifest("scoop.math", ["src"], ["native/hypot.c"])
    for name, source in (("scoop.platform", platform), ("scoop.math", math)):
        build(name, source, libraries / (name + ".slib"))

    run("rust-text", [sys.executable, SPIKE / "build_text.py", "--work-dir", work])
    build(
        "scoop.charset",
        ROOT / "sysroot/libraries/base/src/scoop.charset",
        libraries / "scoop.charset.slib",
    )

    skia = work / "skia"
    shutil.copy2(skia / "libscoop_skia.a", libraries / "libscoop_skia.a")
    shutil.copy2(ndk / "llvm/lib/aarch64-linux-ohos/libc++_static.a", libraries / "libc++_static.a")
    object_dir = work / "native-objects"
    object_dir.mkdir(exist_ok=True)
    for name, sources in (
        (
            "scoop_graphics_ohos",
            [
                *sorted(
                    (ROOT / "sysroot/libraries/ui/src/scoop.graphics/native/shared").glob("*.cpp")
                ),
                ROOT / "sysroot/libraries/ui/src/scoop.graphics/native/linux/gpu.cpp",
                SPIKE / "graphics/gles.cpp",
            ],
        ),
        (
            "scoop_graphics_text_ohos",
            [
                *sorted(
                    (ROOT / "sysroot/libraries/ui/src/scoop.graphics.text/native/shared").glob(
                        "*.cpp"
                    )
                ),
                SPIKE / "graphics/fonts.cpp",
            ],
        ),
    ):
        objects = []
        for index, source in enumerate(sources):
            output = object_dir / f"{name}-{index}.o"
            run(
                f"native-{name}-{index}-{source.stem}",
                [
                    ndk / "llvm/bin/clang++",
                    "--target=aarch64-linux-ohos",
                    "--sysroot=" + str(ndk / "sysroot"),
                    "-std=c++20",
                    "-O2",
                    "-fPIC",
                    "-fno-emulated-tls",
                    "-D_LIBCPP_ENABLE_EXPERIMENTAL",
                    "-DSK_RELEASE",
                    "-DSK_GANESH",
                    "-DSK_SHAPER_HARFBUZZ_AVAILABLE",
                    "-Wall",
                    "-Wextra",
                    "-Werror",
                    "-Wno-unused-parameter",
                    "-I",
                    skia / "source",
                    "-I",
                    ROOT / "sysroot/libraries/ui/src/scoop.graphics",
                    "-I",
                    ROOT / "sysroot/libraries/ui/src/scoop.graphics.text",
                    "-c",
                    source,
                    "-o",
                    output,
                ],
            )
            objects.append(output)
        archive = libraries / ("lib" + name + ".a")
        archive.unlink(missing_ok=True)
        run("archive-" + name, [ndk / "llvm/bin/llvm-ar", "rcs", archive, *objects])
    for name, source in (("scoop.graphics", graphics), ("scoop.graphics.text", text)):
        build(name, source, libraries / (name + ".slib"))
    app_options = [
        "--runtime-root",
        ROOT / "runtime",
        "--unwind-prefix",
        base / "unwind",
        "--link-mode",
        "dynamic",
        "--library-path",
        libraries,
    ]
    build(
        "app",
        SPIKE / "cone",
        work / "libscoop_probe.so",
        [*app_options, "--soname", "libscoop_probe.so"],
    )
    build(
        "callback",
        SPIKE / "callback",
        work / "libscoop_callback.so",
        [*app_options, "--soname", "libscoop_callback.so", "--enable-gc-stress"],
    )
    run(
        "callback-host",
        [
            ndk / "llvm/bin/clang",
            "--target=aarch64-linux-ohos",
            "--sysroot=" + str(ndk / "sysroot"),
            "-fno-emulated-tls",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-I",
            ROOT / "runtime/include",
            SPIKE / "host/check_callback.c",
            "-ldl",
            "-o",
            work / "check-callback",
        ],
    )


if __name__ == "__main__":
    main()

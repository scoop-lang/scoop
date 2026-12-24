"""Build and run the mobile ELF fixtures on one Android ARM64 device."""

import argparse
import os
import shlex
import subprocess
import tempfile
from pathlib import Path

TARGET = "aarch64-linux-android"
MOBILE = Path(__file__).resolve().parents[1] / "hmos-native-app"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--scoop", default="sco.exe" if os.name == "nt" else "scoop")
    parser.add_argument("--serial")
    parser.add_argument("--sysroot", type=Path, required=True)
    parser.add_argument("--ndk", type=Path, default=os.environ.get("ANDROID_NDK_HOME"))
    args = parser.parse_args()
    if args.ndk is None:
        parser.error("supply --ndk or ANDROID_NDK_HOME to build the standalone C host")
    compiler = "clang.exe" if os.name == "nt" else "clang"
    (clang,) = (args.ndk / "toolchains/llvm/prebuilt").glob(f"*/bin/{compiler}")
    root = args.sysroot.resolve()
    include = root / "include"
    if not (include / "scoop_app.h").is_file():
        include = root / "share/scoop/include"
    adb = ["adb", "-s", args.serial] if args.serial else ["adb"]

    def shell(*argv):
        return subprocess.check_output([*adb, "shell", shlex.join(argv)], text=True).strip()

    if "arm64-v8a" not in shell("getprop", "ro.product.cpu.abilist").split(","):
        parser.error("the selected device needs arm64-v8a")
    api = int(shell("getprop", "ro.build.version.sdk"))
    if api < 30:
        parser.error("the selected device needs Android API 30 or later")
    print(f"Android API {api}, page size {shell('getconf', 'PAGE_SIZE')}", flush=True)
    with tempfile.TemporaryDirectory(prefix="scoop-android-") as work:
        work = Path(work)
        executable = work / "smoke"
        library = work / "libscoop_app.so"
        host = work / "host"
        for cone, output, flags in [
            ("smoke", executable, []),
            ("cone", library, ["--soname", library.name]),
        ]:
            subprocess.run(
                [
                    args.scoop,
                    "build",
                    MOBILE / cone,
                    "--release",
                    "--offline",
                    "--target",
                    TARGET,
                    "--sysroot",
                    root,
                    "--target-dir",
                    work / "build",
                    "--lockfile",
                    work / f"{cone}.lock",
                    *flags,
                    "-o",
                    output,
                ],
                check=True,
            )
        subprocess.run(
            [
                clang,
                f"--target={TARGET}30",
                "-O2",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-I",
                include,
                MOBILE / "host.c",
                "-ldl",
                "-o",
                host,
            ],
            check=True,
        )

        remote = shell("mktemp", "-d", "/data/local/tmp/scoop.XXXXXXXX")
        files = [executable, library, host]
        try:
            subprocess.run([*adb, "push", *files, f"{remote}/"], check=True)
            shell("chmod", "755", f"{remote}/smoke", f"{remote}/host")
            # The existing mobile ELF fixture checks both UTF-8 and spaces in argv.
            print(shell(f"{remote}/smoke", "鸿蒙", "hello world"))
            for fail in ("0", "1"):
                print(shell(f"{remote}/host", f"{remote}/{library.name}", fail))
        finally:
            for file in files:
                subprocess.run([*adb, "shell", "rm", f"{remote}/{file.name}"], check=False)
            shell("rmdir", remote)


if __name__ == "__main__":
    main()

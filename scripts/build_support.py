"""Input metadata and output reuse shared by native maintenance builds."""

import errno
import json
import os
import re
import shutil
import subprocess
import tomllib
from contextlib import contextmanager
from pathlib import Path

from target_catalog import CROSS_NATIVE_TARGETS, HMOS_TARGET, native_configuration

ROOT = Path(__file__).resolve().parent.parent
RELEASE_CONFIG = ROOT / "scripts/release.toml"
with RELEASE_CONFIG.open("rb") as source:
    _release = tomllib.load(source)
LLVM_VERSION = _release["llvm"]
SUPPORT_TAG = _release["support_tag"]
SYSTEM_CONES = _release["system_cones"]
GUI_ROOT_CONES = _release["gui_root_cones"]


def cpu_flag(architecture, cpu):
    return {"aarch64": "-mcpu=", "x86_64": "-march="}[architecture] + cpu


def apple_architecture(architecture):
    return {"aarch64": "arm64", "x86_64": "x86_64"}[architecture]


def cross_compiler(explicit=None):
    if explicit:
        return explicit
    prefix = os.environ.get("LLVM_SYS_231_PREFIX")
    executable = "clang.exe" if os.name == "nt" else "clang"
    return str(Path(prefix) / "bin" / executable) if prefix else executable


def select_cross_compiler(parser, args, prefix):
    if args.target in CROSS_NATIVE_TARGETS:
        if args.native_sysroot is None and args.target != HMOS_TARGET:
            parser.error(f"--native-sysroot is required for {args.target}")
        args.native_sysroot = (args.native_sysroot or prefix / "native/sysroot").resolve()
        args.cc = cross_compiler(args.cc)
    elif args.native_sysroot is not None:
        parser.error("--native-sysroot requires a cross-compilation target")


def configure_cross_cmake(options, target, compiler, native_sysroot, *, cxx=False):
    config = native_configuration(target)
    if target == HMOS_TARGET:
        options["CMAKE_C_FLAGS"] += " -fPIC -fno-emulated-tls"
    tools = Path(compiler).parent
    suffix = ".exe" if os.name == "nt" else ""
    options.update(
        CMAKE_SYSTEM_NAME="WASI" if config["os"] == "wasi" else "Linux",
        CMAKE_SYSTEM_PROCESSOR=config["arch"],
        CMAKE_SYSROOT=str(native_sysroot),
        CMAKE_C_COMPILER_TARGET=config["llvm_triple"],
        CMAKE_TRY_COMPILE_TARGET_TYPE="STATIC_LIBRARY",
        CMAKE_AR=str(tools / ("llvm-ar" + suffix)),
        CMAKE_RANLIB=str(tools / ("llvm-ranlib" + suffix)),
        CMAKE_FIND_ROOT_PATH_MODE_PROGRAM="NEVER",
        CMAKE_FIND_ROOT_PATH_MODE_LIBRARY="ONLY",
        CMAKE_FIND_ROOT_PATH_MODE_INCLUDE="ONLY",
        CMAKE_FIND_ROOT_PATH_MODE_PACKAGE="ONLY",
    )
    if cxx:
        options.update(
            CMAKE_CXX_COMPILER=str(tools / ("clang++" + suffix)),
            CMAKE_CXX_COMPILER_TARGET=options["CMAKE_C_COMPILER_TARGET"],
            CMAKE_CXX_FLAGS=options["CMAKE_C_FLAGS"],
        )


def gn_cpu(architecture):
    return {"aarch64": "arm64", "x86_64": "x64"}[architecture]


def source_patch_environment(source, environment=None):
    # Git otherwise treats archive sources as a subdirectory of an enclosing
    # checkout and silently skips patch paths outside that repository prefix.
    return dict(
        os.environ if environment is None else environment,
        GIT_CEILING_DIRECTORIES=str(Path(source).resolve().parent),
    )


@contextmanager
def build_lock(path):
    with path.open("a+b") as lock:
        if os.name == "nt":
            import msvcrt

            lock.seek(0)
            while True:
                try:
                    msvcrt.locking(lock.fileno(), msvcrt.LK_LOCK, 1)
                    break
                except OSError as error:
                    # LK_LOCK retries for ten seconds; a real build can take longer.
                    if error.errno not in (errno.EACCES, errno.EDEADLK):
                        raise
            try:
                yield
            finally:
                lock.seek(0)
                msvcrt.locking(lock.fileno(), msvcrt.LK_UNLCK, 1)
        else:
            import fcntl

            fcntl.flock(lock, fcntl.LOCK_EX)
            yield


def configure_cmake(command, **options):
    """Run a CMake configure command against a possibly existing build tree.

    CMake rejects a different source directory and can discard the requested
    -D options when changing compilers. Start with a fresh cache in either case.
    """
    cwd = Path(options.get("cwd") or ".")
    objects = cwd / command[command.index("-B") + 1]
    cache = objects / "CMakeCache.txt"
    if cache.is_file():
        cached = dict(
            re.findall(
                r"^(CMAKE_(?:HOME_DIRECTORY|\w+_COMPILER)):[A-Z]+=(.*)$",
                cache.read_text(encoding="utf-8", errors="replace"),
                re.M,
            )
        )
        previous_source = cached.get("CMAKE_HOME_DIRECTORY")
        source = cwd / command[command.index("-S") + 1]
        fresh = previous_source is not None and Path(previous_source).resolve() != source.resolve()
        for argument in map(str, command):
            requested = re.fullmatch(r"-D(CMAKE_\w+_COMPILER)=(.*)", argument)
            if (
                requested
                and requested[1] in cached
                and Path(cached[requested[1]]) != Path(requested[2])
            ):
                fresh = True
                break
        if fresh:
            cache.unlink()
            shutil.rmtree(objects / "CMakeFiles", ignore_errors=True)
    subprocess.run(command, check=True, **options)


def metadata(path):
    path = Path(path)
    info = path.stat()
    return [str(path), info.st_mtime_ns, info.st_size]


def source_metadata(source, directories):
    files = []
    for directory in directories:
        root = source / directory
        if not root.is_dir():
            raise ValueError(f"source directory is missing: {root}")
        for parent, children, names in os.walk(root):
            children[:] = sorted(name for name in children if name != ".git")
            files.extend(metadata(Path(parent) / name) for name in sorted(names))
    return files


def reusable(record, inputs, outputs):
    if not record.exists():
        return False
    saved = json.loads(record.read_text())
    return (
        saved.get("inputs") == inputs
        and all(path.exists() for path in outputs)
        and all(metadata(Path(value[0])) == value for value in saved["dependencies"])
    )


def save_record(path, inputs, objects, tools=()):
    dependencies = {Path(tool) for tool in tools}
    for name in dependency_paths(objects):
        value = Path(name)
        value = (value if value.is_absolute() else objects / value).resolve()
        if not value.is_relative_to(objects.parent.resolve()):
            dependencies.add(value)
    state = {"inputs": inputs, "dependencies": [metadata(path) for path in sorted(dependencies)]}
    temporary = path.with_suffix(".new")
    temporary.write_text(json.dumps(state, separators=(",", ":")) + "\n")
    temporary.replace(path)


def dependency_paths(objects):
    names = set()
    if (objects / "build.ninja").is_file():
        # Ninja consumes compiler depfiles into its dependency log. Read the
        # actual header inputs only after a build, never during a reuse check.
        command = ["ninja", "-C", str(objects), "-t", "deps"]
        with subprocess.Popen(
            command, stdout=subprocess.PIPE, text=True, encoding="utf-8"
        ) as process:
            for line in process.stdout:
                if line.startswith("    "):
                    names.add(line[4:].rstrip("\r\n"))
            if process.wait():
                raise subprocess.CalledProcessError(process.returncode, command)
    else:
        for depfile in objects.rglob("*.d"):
            content = depfile.read_text(encoding="utf-8").replace("\\\n", " ")
            # OpenSSL's Microsoft build writes /showIncludes output to .d files.
            if "Note: including file:" in content:
                names.update(
                    line.removeprefix("Note: including file:").strip()
                    for line in content.splitlines()
                    if line.startswith("Note: including file:")
                )
                continue
            if not content.strip():
                continue
            # CMake runs each Makefile link command from the target's directory.
            base = (
                depfile.parents[2]
                if depfile.name == "link.d" and depfile.parent.parent.name == "CMakeFiles"
                else objects
            ).resolve()
            for rule in content.splitlines():
                if not rule.strip() or rule.rstrip().endswith(":"):
                    continue
                _, separator, prerequisites = rule.partition(": ")
                if not separator:
                    raise ValueError(f"invalid compiler depfile: {depfile}")
                for token in re.findall(r"(?:\\.|[^\s])+", prerequisites):
                    name = Path(re.sub(r"\\(.)", r"\1", token).replace("$$", "$"))
                    names.add(str(name if name.is_absolute() else base / name))
    return names

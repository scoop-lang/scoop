#!/usr/bin/env python3
"""Add a small native host probe to a project created with scoop hmos."""

import argparse
import shutil
import subprocess
from pathlib import Path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("project", type=Path)
    parser.add_argument("--scoop", type=Path, required=True)
    args = parser.parse_args()
    project = args.project.resolve()
    sources = Path(__file__).resolve().parent
    subprocess.run(
        [
            args.scoop.absolute(),
            "hmos",
            "new",
            project,
            "--group",
            "dev.scoop",
            "--name",
            "uiresearch",
            "--bundle-id",
            "dev.scoop.uiresearch",
        ],
        check=True,
    )
    native = project / "hmos/entry/src/main/cpp"
    shutil.copyfile(sources / "probe.cpp", native / "probe.cpp")
    shutil.copyfile(sources / "Index.ets", project / "hmos/entry/src/main/ets/pages/Index.ets")
    bridge = native / "bridge.cpp"
    code = bridge.read_text()
    code = code.replace(
        "static napi_value exports(napi_env env, napi_value object) {",
        "napi_value UiProbeExports(napi_env, napi_value);\n\n"
        "static napi_value exports(napi_env env, napi_value object) {",
    )
    code = code.replace("    return object;", "    return UiProbeExports(env, object);")
    bridge.write_text(code)
    declarations = native / "types/libscoop_bridge/index.d.ts"
    declarations.write_text(declarations.read_text() + (sources / "index.d.ts").read_text())
    cmake = native / "CMakeLists.txt"
    cmake.write_text(
        cmake.read_text()
        + "\ntarget_sources(scoop_bridge PRIVATE probe.cpp)\n"
        + "target_compile_options(scoop_bridge PRIVATE -Wall -Wextra -Werror "
        + "-Wno-unused-command-line-argument)\n"
        + "target_link_libraries(scoop_bridge PRIVATE libace_ndk.z.so "
        + "libnative_vsync.so libnative_drawing.so libuv.so)\n"
    )
    profile = project / "hmos/entry/build-profile.json5"
    profile.write_text(profile.read_text().replace("-DOHOS_STL=none", "-DOHOS_STL=c++_shared"))
    print(project)


if __name__ == "__main__":
    main()

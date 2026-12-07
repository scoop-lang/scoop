#!/usr/bin/env python3
"""Prepare an ordinary ArkTS XComponent application around the Scoop probe."""

import argparse
import json
import shutil
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
SPIKE = Path(__file__).resolve().parent


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tools-root", required=True, type=Path)
    parser.add_argument("--work-dir", required=True, type=Path)
    args = parser.parse_args()
    tools = args.tools_root.resolve()
    work = args.work_dir.resolve()
    project = work / "hap"
    ndk = tools / "sdk/default/openharmony/native"

    def write(name, contents):
        path = project / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(
            contents if isinstance(contents, str) else json.dumps(contents, indent=2) + "\n"
        )

    write("hvigor/hvigor-config.json5", {"modelVersion": "5.0.0", "dependencies": {}})
    write(
        "oh-package.json5",
        {
            "modelVersion": "5.0.0",
            "name": "scoop-harmony-probe",
            "version": "1.0.0",
            "dependencies": {},
        },
    )
    write(
        "build-profile.json5",
        {
            "app": {
                "signingConfigs": [],
                "products": [
                    {
                        "name": "default",
                        "compatibleSdkVersion": "26.0.0",
                        "targetSdkVersion": "26.0.1",
                        "runtimeOS": "HarmonyOS",
                    }
                ],
                "buildModeSet": [{"name": "debug"}, {"name": "release"}],
            },
            "modules": [
                {
                    "name": "entry",
                    "srcPath": "./entry",
                    "targets": [{"name": "default", "applyToProducts": ["default"]}],
                }
            ],
        },
    )
    write(
        "hvigorfile.ts",
        "import { appTasks } from '@ohos/hvigor-ohos-plugin';\nexport default { system: appTasks, plugins: [] };\n",
    )
    write(
        "entry/hvigorfile.ts",
        "import { hapTasks } from '@ohos/hvigor-ohos-plugin';\nexport default { system: hapTasks, plugins: [] };\n",
    )
    write(
        "entry/build-profile.json5",
        {"apiType": "stageMode", "buildOption": {}, "targets": [{"name": "default"}]},
    )
    write(
        "entry/oh-package.json5",
        {
            "modelVersion": "5.0.0",
            "name": "entry",
            "version": "1.0.0",
            "dependencies": {"libentry.so": "file:./src/main/cpp/types/libentry"},
        },
    )
    write(
        "entry/src/main/cpp/types/libentry/oh-package.json5",
        {"name": "libentry.so", "version": "1.0.0", "types": "./index.d.ts"},
    )
    write(
        "AppScope/app.json5",
        {
            "app": {
                "bundleName": "dev.scoop.harmony.probe",
                "vendor": "scoop",
                "versionCode": 1000000,
                "versionName": "1.0.0",
                "icon": "$media:app_icon",
                "label": "$string:app_name",
            }
        },
    )
    write(
        "AppScope/resources/base/element/string.json",
        {"string": [{"name": "app_name", "value": "Scoop Harmony Probe"}]},
    )
    write(
        "AppScope/resources/base/media/app_icon.svg",
        '<svg xmlns="http://www.w3.org/2000/svg" width="128" height="128"><rect width="128" height="128" rx="28" fill="#2666d9"/><path d="M90 35H52Q32 35 32 52T52 69H76Q96 69 96 86T76 103H36" fill="none" stroke="white" stroke-width="12"/></svg>\n',
    )
    write(
        "entry/src/main/module.json5",
        {
            "module": {
                "name": "entry",
                "type": "entry",
                "mainElement": "EntryAbility",
                "deviceTypes": ["phone", "tablet"],
                "deliveryWithInstall": True,
                "installationFree": False,
                "pages": "$profile:main_pages",
                "abilities": [
                    {
                        "name": "EntryAbility",
                        "srcEntry": "./ets/entryability/EntryAbility.ets",
                        "exported": True,
                        "label": "$string:app_name",
                        "icon": "$media:app_icon",
                        "startWindowIcon": "$media:app_icon",
                        "startWindowBackground": "$color:start_window_background",
                        "skills": [
                            {
                                "entities": ["entity.system.home"],
                                "actions": ["ohos.want.action.home"],
                            }
                        ],
                    }
                ],
            }
        },
    )
    write("entry/src/main/resources/base/profile/main_pages.json", {"src": ["pages/Index"]})
    write(
        "entry/src/main/resources/base/element/color.json",
        {"color": [{"name": "start_window_background", "value": "#f5f7fc"}]},
    )
    for source, destination in (
        ("EntryAbility.ets", "entry/src/main/ets/entryability/EntryAbility.ets"),
        ("Index.ets", "entry/src/main/ets/pages/Index.ets"),
        ("index.d.ts", "entry/src/main/cpp/types/libentry/index.d.ts"),
    ):
        write(destination, (SPIKE / "host" / source).read_text())
    modules = project / "node_modules/@ohos"
    modules.mkdir(parents=True, exist_ok=True)
    for name in ("hvigor", "hvigor-ohos-plugin"):
        link = modules / name
        if not link.exists():
            link.symlink_to(tools / "hvigor" / name, target_is_directory=True)
    native = project / "entry/libs/arm64-v8a"
    native.mkdir(parents=True, exist_ok=True)
    subprocess.run(
        [
            str(ndk / "llvm/bin/clang++"),
            "--target=aarch64-linux-ohos",
            "--sysroot=" + str(ndk / "sysroot"),
            "-std=c++20",
            "-O2",
            "-fPIC",
            "-shared",
            "-fno-emulated-tls",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-Wno-deprecated-declarations",
            "-I",
            str(ROOT / "runtime/include"),
            str(SPIKE / "host/entry.cpp"),
            "-lace_napi.z",
            "-lace_ndk.z",
            "-lhilog_ndk.z",
            "-lEGL",
            "-lGLESv3",
            "-o",
            str(native / "libentry.so"),
        ],
        check=True,
    )
    shutil.copy2(work / "libscoop_probe.so", native / "libscoop_probe.so")
    shutil.copy2(ndk / "llvm/lib/aarch64-linux-ohos/libc++_shared.so", native / "libc++_shared.so")
    print(project)


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Exercise the Harmony libuv watch and attached Scoop window scope in an ordinary HAP."""

import argparse
import json
import re
import shutil
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tooling/scoop-hmos/tests"))
from verify_device import Validation  # noqa: E402


class AsyncValidation(Validation):
    def prepare(self):
        self.bundle = "dev.scoop.hmosasyncio"
        self.tool(
            "new",
            "new",
            self.project,
            "--group",
            "scoop",
            "--name",
            "hmosasyncio",
            "--bundle-id",
            self.bundle,
        )
        source = Path(__file__).parent
        native = self.project / "hmos/entry/src/main/cpp"
        shutil.copyfile(source / "app.scoop", self.source)
        shutil.copyfile(source / "bridge.cpp", native / "bridge.cpp")
        shutil.copyfile(
            source / "Index.ets", self.project / "hmos/entry/src/main/ets/pages/Index.ets"
        )
        (self.project / "native").mkdir()
        shutil.copyfile(source / "probe.cpp", self.project / "native/probe.cpp")
        (native / "types/libscoop_bridge/index.d.ts").write_text(
            "export const report: (operation: number) => string;\n"
        )
        cmake = native / "CMakeLists.txt"
        cmake.write_text(
            cmake.read_text()
            + "\ntarget_link_libraries(scoop_bridge PRIVATE libuv.so)\n"
            + "target_compile_options(scoop_bridge PRIVATE -Wall -Wextra -Werror -Wno-unused-command-line-argument)\n"
        )
        profile = self.project / "hmos/entry/build-profile.json5"
        profile.write_text(profile.read_text().replace("-DOHOS_STL=none", "-DOHOS_STL=c++_shared"))
        module = self.project / "hmos/entry/src/main/module.json5"
        data = json.loads(module.read_text())
        data["module"]["requestPermissions"] = [{"name": "ohos.permission.INTERNET"}]
        module.write_text(json.dumps(data, indent=2) + "\n")
        manifest = self.project / "Cone.toml"
        manifest.write_text(
            manifest.read_text()
            + "\n[dependencies]\n"
            + "".join(
                f'"scoop:{name}" = "0.1.0"\n'
                for name in (
                    "scoop.std",
                    "scoop.platform",
                    "scoop.asyncio",
                    "scoop.window",
                    "scoop.window.asyncio",
                )
            )
            + '\n[native]\ncxx = true\ncxx_flags = ["-Wall", "-Wextra", "-Werror"]\n'
            + '\n[[native.sources]]\npath = "native/probe.cpp"\n'
        )

    def click(self, key):
        node = next(item for item in self.layout() if item.get("key") == key)
        left, top, right, bottom = map(int, re.findall(r"-?\d+", node["origBounds"]))
        self.shell(
            key, "uitest", "uiInput", "click", str((left + right) // 2), str((top + bottom) // 2)
        )

    def report(self):
        self.click("refresh")
        text = self.wait_text("report")["text"]
        result = {key: int(value) for key, value in re.findall(r"(\w+)=(\d+)", text)}
        print(result, flush=True)
        return result

    def run(self):
        self.prepare()
        self.tool(
            "run-asyncio",
            "run",
            self.project,
            "--profile",
            "release",
            "--device",
            self.args.device,
            "--no-sign",
        )
        self.wait_text("report")
        time.sleep(1)
        initial = self.report()
        expected = {
            "ready": 1,
            "removed": 1,
            "rejected": 2,
            "connected": 1,
            "tcp": 1,
            "timers": 1,
            "deadlines": 1,
            "started": 1,
            "cleaned": 0,
            "destroyed": 0,
            "closed": 0,
            "wakes": 0,
            "failures": 0,
        }
        assert initial == expected, initial
        self.click("wake")
        time.sleep(0.3)
        expected["wakes"] = 1
        assert self.report() == expected
        self.click("close")
        time.sleep(0.3)
        expected.update(cleaned=1, destroyed=1, closed=1)
        assert self.report() == expected
        time.sleep(0.5)
        self.click("close")
        assert self.report() == expected
        self.shell("restart-stop", "aa", "force-stop", self.bundle)
        self.shell("restart-start", "aa", "start", "-b", self.bundle, "-a", "EntryAbility")
        self.wait_text("report")
        time.sleep(0.7)
        expected.update(cleaned=0, destroyed=0, closed=0, wakes=0)
        assert self.report() == expected
        self.click("cancel")
        time.sleep(0.3)
        expected.update(cleaned=1, destroyed=1, closed=1)
        assert self.report() == expected
        self.shell("failure-stop", "aa", "force-stop", self.bundle)
        self.shell("failure-start", "aa", "start", "-b", self.bundle, "-a", "EntryAbility")
        self.wait_text("report")
        time.sleep(0.7)
        self.click("failure")
        time.sleep(0.3)
        expected["failures"] = 1
        assert self.report() == expected
        print(
            "Passed borrowed watch retirement, TCP, timer, scope context, worker wake and asynchronous close",
            flush=True,
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("tool", "scoop", "sysroot", "tools-root", "work-dir"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--device", required=True)
    args = parser.parse_args()
    args.work_dir.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="asyncio-", dir=args.work_dir) as temporary:
        validation = AsyncValidation(args, Path(temporary) / "Asyncio")
        try:
            validation.run()
        finally:
            validation.command("uninstall", [*validation.hdc, "uninstall", validation.bundle])
            validation.shell("remove-layout", "rm", "-f", validation.remote_layout)


if __name__ == "__main__":
    main()

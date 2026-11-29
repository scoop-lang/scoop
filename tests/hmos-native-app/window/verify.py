#!/usr/bin/env python3
"""Exercise the formal Harmony window/Surface backends in an ordinary HAP."""

import argparse
import re
import shutil
import sys
import tempfile
import time
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tooling/scoop-hmos/tests"))
from verify_device import Validation  # noqa: E402


class WindowValidation(Validation):
    def prepare(self):
        self.bundle = "dev.scoop.hmoswindow"
        self.tool(
            "new",
            "new",
            self.project,
            "--group",
            "scoop",
            "--name",
            "hmoswindow",
            "--bundle-id",
            self.bundle,
        )
        sources = Path(__file__).parent
        native = self.project / "hmos/entry/src/main/cpp"
        shutil.copyfile(sources / "app.scoop", self.source)
        shutil.copyfile(sources / "bridge.cpp", native / "bridge.cpp")
        shutil.copyfile(
            sources / "Index.ets", self.project / "hmos/entry/src/main/ets/pages/Index.ets"
        )
        (self.project / "native").mkdir()
        shutil.copyfile(sources / "vsync.cpp", self.project / "native/vsync.cpp")
        (native / "types/libscoop_bridge/index.d.ts").write_text(
            "export const start: (context: Object, density: number) => string;\n"
            "export const action: (operation: number, value?: number, second?: number) => string;\n"
        )
        cmake = native / "CMakeLists.txt"
        cmake.write_text(
            cmake.read_text()
            + "\ntarget_link_libraries(scoop_bridge PRIVATE libace_ndk.z.so libnative_window.so libuv.so)\n"
            + "target_compile_options(scoop_bridge PRIVATE -Wall -Wextra -Werror -Wno-unused-command-line-argument)\n"
        )
        profile = self.project / "hmos/entry/build-profile.json5"
        profile.write_text(profile.read_text().replace("-DOHOS_STL=none", "-DOHOS_STL=c++_shared"))
        ability = self.project / "hmos/entry/src/main/ets/entryability/EntryAbility.ets"
        code = ability.read_text()
        code = "import bridge from 'libscoop_bridge.so';\n" + code
        code = code.replace(
            "export default class EntryAbility extends UIAbility {",
            "export default class EntryAbility extends UIAbility {\n"
            + "  onForeground(): void { bridge.action(6, 1); }\n"
            + "  onBackground(): void { bridge.action(6, 0); }\n",
        )
        ability.write_text(code)
        manifest = self.project / "Cone.toml"
        manifest.write_text(
            manifest.read_text()
            + "\n[dependencies]\n"
            + "".join(
                f'"scoop:{name}" = "0.1.0"\n'
                for name in (
                    "scoop.std",
                    "scoop.platform",
                    "scoop.math",
                    "scoop.graphics",
                    "scoop.window",
                    "scoop.surface",
                )
            )
            + '\n[native]\ncxx = true\ncxx_flags = ["-Wall", "-Wextra", "-Werror"]\n'
            + '\n[[native.sources]]\npath = "native/vsync.cpp"\n'
            + '\n[[native.libraries]]\nname = "dl"\n'
        )

    def click(self, key):
        item = next(node for node in self.layout() if node.get("key") == key)
        left, top, right, bottom = map(int, re.findall(r"-?\d+", item["origBounds"]))
        self.shell(
            key, "uitest", "uiInput", "click", str((left + right) // 2), str((top + bottom) // 2)
        )

    def report(self):
        self.click("refresh")
        text = self.wait_text("report")["text"]
        result = {key: float(value) for key, value in re.findall(r"(\w+)=([\d.]+)", text)}
        if "accepted" not in result:
            raise RuntimeError(text)
        return result

    def stable(self):
        time.sleep(0.7)
        before = self.report()
        time.sleep(0.7)
        after = self.report()
        for key in ("accepted", "requests", "callbacks"):
            if before[key] != after[key]:
                raise RuntimeError(f"idle {key} changed: {before} -> {after}")
        print(after, flush=True)
        return after

    def pixels(self, state, name):
        item = next(node for node in self.layout() if node.get("key") == "surface")
        left, top, _, _ = map(int, re.findall(r"-?\d+", item["origBounds"]))
        remote = self.remote_layout + ".png"
        local = self.work / f"{name}.png"
        self.shell(name, "uitest", "screenCap", "-p", remote)
        self.command(name + "-receive", [*self.hdc, "file", "recv", remote, local])
        self.shell(name + "-remove", "rm", "-f", remote)
        with Image.open(local) as screenshot:
            pixels = screenshot.convert("RGB")
            for x, y, expected in (
                (8, 8, (255, 0, 0)),
                (20, 52, (0, 0, 255)),
                (44, 76, (0, 255, 0)),
            ):
                point = (round(left + x * state["scale"]), round(top + y * state["scale"]))
                actual = pixels.getpixel(point)
                assert all(abs(a - b) <= 20 for a, b in zip(actual, expected, strict=True)), (
                    name,
                    point,
                    actual,
                    expected,
                )

    def run(self):
        self.prepare()
        self.tool(
            "run-window",
            "run",
            self.project,
            "--profile",
            "release",
            "--device",
            self.args.device,
            "--no-sign",
        )
        self.wait_text("report")
        first = self.stable()
        assert (
            first["accepted"] >= 1
            and first["deadlines"] == 1
            and first["requests"] >= 1
            and first["callbacks"] >= 1
            and first["posts"] == 1
        ), first
        self.pixels(first, "initial-pixels")
        self.click("frame")
        second = self.stable()
        assert second["count"] == 1 and second["accepted"] > first["accepted"], second
        self.click("animate")
        animation = self.stable()
        assert animation["accepted"] > second["accepted"] + 2, animation
        self.click("resize")
        resized = self.stable()
        assert resized["height"] < animation["height"], resized
        self.click("zero")
        zero = self.stable()
        assert zero["height"] == 0 and zero["accepted"] == resized["accepted"], zero
        self.click("zero")
        restored = self.stable()
        assert restored["accepted"] > zero["accepted"], restored
        self.click("discard")
        discarded = self.stable()
        assert discarded["discarded"] >= 1 and discarded["accepted"] > restored["accepted"], (
            discarded
        )
        self.click("recreate")
        recreated = self.stable()
        assert (
            recreated["count"] == 1
            and recreated["closed"] == 0
            and recreated["accepted"] > discarded["accepted"]
        ), recreated
        self.pixels(recreated, "recreated-pixels")
        self.click("surface")
        touched = self.stable()
        assert touched["count"] == 2 and touched["contacts"] == 1, touched
        self.shell("background", "uitest", "uiInput", "keyEvent", "Home")
        time.sleep(0.3)
        self.shell("foreground", "aa", "start", "-b", self.bundle, "-a", "EntryAbility")
        foreground = self.stable()
        assert foreground["count"] == 2 and foreground["closed"] == 0, foreground
        self.click("close")
        closed = self.stable()
        assert closed["closed"] == 1 and closed["destroyed"] == 1, closed
        print(
            "Passed owner deadlines, idle VSync, animation, resize, zero size, discarded frames, surface recreation, touch, foreground and pending close",
            flush=True,
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("tool", "scoop", "sysroot", "tools-root", "work-dir"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--device", required=True)
    args = parser.parse_args()
    args.work_dir.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="window-", dir=args.work_dir) as temporary:
        validation = WindowValidation(args, Path(temporary) / "Window")
        try:
            validation.run()
        finally:
            validation.command("uninstall", [*validation.hdc, "uninstall", validation.bundle])
            validation.shell("remove-layout", "rm", "-f", validation.remote_layout)


if __name__ == "__main__":
    main()

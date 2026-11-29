#!/usr/bin/env python3
"""Exercise real Scoop UI controls, accessibility and async lifetime in a HAP."""

import argparse
import json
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


class UiValidation(Validation):
    def prepare(self):
        self.bundle = "dev.scoop.hmosui"
        self.tool(
            "new",
            "new",
            self.project,
            "--group",
            "scoop",
            "--name",
            "hmosui",
            "--bundle-id",
            self.bundle,
        )
        sources = Path(__file__).parent
        native = self.project / "hmos/entry/src/main/cpp"
        shutil.copyfile(sources / "app.scoop", self.source)
        shutil.copyfile(sources / "bridge.cpp", native / "bridge.cpp")
        shutil.copyfile(sources / "Index.ets", self.host / "entry/src/main/ets/pages/Index.ets")
        (self.project / "native").mkdir()
        for name in ("vsync.cpp", "accessibility.cpp"):
            shutil.copyfile(sources / name, self.project / "native" / name)
        (native / "types/libscoop_bridge/index.d.ts").write_text(
            "export const start: (context: Object, density: number) => string;\n"
            "export const action: (operation: number, value?: number, second?: number) => string;\n"
        )
        cmake = native / "CMakeLists.txt"
        cmake.write_text(
            cmake.read_text()
            + "\ntarget_link_libraries(scoop_bridge PRIVATE libace_ndk.z.so libnative_window.so libuv.so)\n"
            "target_compile_options(scoop_bridge PRIVATE -Wall -Wextra -Werror -Wno-unused-command-line-argument)\n"
        )
        profile = self.host / "entry/build-profile.json5"
        profile.write_text(profile.read_text().replace("-DOHOS_STL=none", "-DOHOS_STL=c++_shared"))
        ability = self.host / "entry/src/main/ets/entryability/EntryAbility.ets"
        code = "import bridge from 'libscoop_bridge.so';\n" + ability.read_text()
        code = code.replace(
            "export default class EntryAbility extends UIAbility {",
            "export default class EntryAbility extends UIAbility {\n"
            "  onForeground(): void { bridge.action(6, 1); }\n"
            "  onBackground(): void { bridge.action(6, 0); }\n",
        )
        ability.write_text(code)
        module = self.host / "entry/src/main/module.json5"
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
                    "scoop.math",
                    "scoop.graphics",
                    "scoop.graphics.text",
                    "scoop.icons.lucide",
                    "scoop.window",
                    "scoop.surface",
                    "scoop.asyncio",
                    "scoop.window.asyncio",
                    "scoop.ui",
                    "scoop.ui.component",
                    "scoop.ui.style",
                    "scoop.ui.style.shadcn",
                )
            )
            + '\n[native]\ncxx = true\ncxx_flags = ["-Wall", "-Wextra", "-Werror"]\n'
            + '\n[[native.sources]]\npath = "native/vsync.cpp"\n'
            + '\n[[native.sources]]\npath = "native/accessibility.cpp"\n'
            + '\n[[native.libraries]]\nname = "dl"\n'
        )

    def node(self, key):
        return next(node for node in self.layout() if node.get("key") == key)

    def click(self, key):
        item = self.node(key)
        left, top, right, bottom = map(int, re.findall(r"-?\d+", item["origBounds"]))
        self.shell(
            key, "uitest", "uiInput", "click", str((left + right) // 2), str((top + bottom) // 2)
        )

    def report(self):
        self.click("refresh")
        text = self.wait_text("report")["text"]
        result = {key: float(value) for key, value in re.findall(r"(\w+)=([\d.]+)", text)}
        if "count" not in result:
            raise RuntimeError(text)
        return result

    def stable(self):
        time.sleep(0.7)
        return self.report()

    def pixels(self):
        area = self.node("surface")
        bounds = tuple(map(int, re.findall(r"-?\d+", area["origBounds"])))
        remote = "/data/local/tmp/scoop-ui.png"
        local = self.work / "ui.png"
        self.shell("screen", "uitest", "screenCap", "-p", remote)
        self.command("receive-screen", [*self.hdc, "file", "recv", remote, local])
        self.shell("remove-screen", "rm", "-f", remote)
        with Image.open(local) as picture:
            colors = picture.convert("RGB").crop(bounds).getcolors(1_000_000)
        assert colors and len(colors) > 32, "Scoop UI did not paint its text and icon"

    def run(self):
        self.prepare()
        self.tool("build", "build", self.project, "--profile", "release", "--no-sign")
        self.install("ui")
        self.wait_text("report")
        first = self.stable()
        assert first["io"] == 1 and first["timers"] == 1 and first["count"] == 0, first
        button = self.node("increment")
        assert button["type"] == "Button" and button["clickable"] == "true", button
        self.pixels()
        self.click("increment")
        clicked = self.stable()
        assert clicked["count"] == 1, clicked
        self.click("activate")
        activated = self.stable()
        assert (
            activated["count"] == 2 and activated["activated"] == 1 and activated["rejected"] == 0
        ), activated
        self.click("wake")
        woken = self.stable()
        assert woken["timers"] == 2, woken
        self.click("resize")
        resized = self.stable()
        assert resized["width"] < first["width"], resized
        self.click("increment")
        assert self.stable()["count"] == 3
        self.click("rotate")
        rotated = self.stable()
        assert rotated["width"] > resized["width"], rotated
        self.click("increment")
        assert self.stable()["count"] == 4
        self.click("rotate")
        self.stable()
        self.click("recreate")
        recreated = self.stable()
        assert recreated["count"] == 4 and recreated["closed"] == 0, recreated
        self.click("activate")
        rebound = self.stable()
        assert rebound["count"] == 5 and rebound["activated"] == 2, rebound
        self.shell("background", "uitest", "uiInput", "keyEvent", "Home")
        time.sleep(0.3)
        self.shell("foreground", "aa", "start", "-b", self.bundle, "-a", "EntryAbility")
        foreground = self.stable()
        assert foreground["count"] == 5 and foreground["closed"] == 0, foreground
        idle = self.stable()
        assert idle["callbacks"] == foreground["callbacks"], (foreground, idle)
        self.click("close")
        closed = self.stable()
        assert closed["closed"] == 1 and closed["destroyed"] == 1 and closed["cleaned"] == 1, closed
        self.click("activate")
        retired = self.stable()
        assert retired["rejected"] == 1 and retired["count"] == 5, retired
        print(
            "Passed real controls, system semantic query, foreign-thread accessibility actions, "
            "TCP/timer updates, resize hits, surface rebind, background, idle frames and close",
            flush=True,
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("tool", "scoop", "sysroot", "tools-root", "work-dir"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--device", required=True)
    args = parser.parse_args()
    args.work_dir.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="ui-", dir=args.work_dir) as temporary:
        validation = UiValidation(args, Path(temporary) / "UI")
        try:
            validation.run()
        finally:
            validation.command("uninstall", [*validation.hdc, "uninstall", validation.bundle])
            validation.shell("remove-layout", "rm", "-f", validation.remote_layout)


if __name__ == "__main__":
    main()

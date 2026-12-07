#!/usr/bin/env python3
"""Exercise the shared Gallery through its delivered Harmony host."""

import argparse
import importlib.util
import re
import time
from pathlib import Path

SOURCE = Path(__file__).parents[1] / "ui/verify.py"
SPEC = importlib.util.spec_from_file_location("ui_verification", SOURCE)
UI = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(UI)


class GalleryValidation(UI.UiValidation):
    def tap(self, x, y):
        self.shell("tap", "uitest", "uiInput", "click", str(x), str(y))

    def tap_node(self, node):
        left, top, right, bottom = map(int, re.findall(r"-?\d+", node["origBounds"]))
        self.tap((left + right) // 2, (top + bottom) // 2)

    def text(self, value, kind=None):
        return next(
            node
            for node in self.layout()
            if node.get("text") == value
            and (kind is None or node.get("type") == kind)
            and node.get("visible") == "true"
        )

    def wait_value(self, value, kind=None):
        deadline = time.monotonic() + 12
        while time.monotonic() < deadline:
            try:
                return self.text(value, kind)
            except StopIteration:
                time.sleep(0.2)
        raise AssertionError(f"Gallery did not display {value!r}")

    def capture(self, name, key="scoop-surface"):
        remote = "/data/local/tmp/scoop-gallery.png"
        local = self.work / f"{name}.png"
        self.shell("screen", "uitest", "screenCap", "-p", remote)
        self.command("receive-screen", [*self.hdc, "file", "recv", remote, local])
        self.shell("remove-screen", "rm", "-f", remote)
        bounds = tuple(map(int, re.findall(r"-?\d+", self.node(key)["origBounds"])))
        with UI.Image.open(local) as image:
            crop = image.convert("RGB").crop(bounds)
            colors = crop.getcolors(1_000_000)
            assert colors and len(colors) > 32, "Gallery did not paint"
            return crop.tobytes()

    def run(self):
        self.bundle = "org.scoop.uigallery"
        self.tool(
            "run-gallery",
            "run",
            self.project,
            "--profile",
            "release",
            "--no-sign",
            "--device",
            self.args.device,
        )
        self.wait_text("gallery-entry-Button", "Button")
        self.capture("catalog")
        self.click("gallery-entry-Button")
        self.wait_value("Action count: 0")
        self.tap_node(self.text("Continue", "Button"))
        self.wait_value("Action count: 1")
        self.capture("button")
        self.click("gallery-back")
        self.click("gallery-entry-Input")
        self.wait_value("Current value: Scoop")
        field = self.text("Scoop", "TextInput")
        left, top, right, bottom = map(int, re.findall(r"-?\d+", field["origBounds"]))
        self.tap(right - 12, (top + bottom) // 2)
        time.sleep(0.8)
        self.capture("keyboard")
        # Actual Xiaoyi Chinese QWERTY keys/candidate on the documented emulator profile.
        self.tap(889, 2370)
        self.tap(950, 2000)
        self.wait_value("Scoop", "TextInput")
        self.tap(111, 1820)
        self.wait_value("Scoop你", "TextInput")
        self.shell("hide-keyboard", "uitest", "uiInput", "keyEvent", "Back")
        self.wait_value("Current value: Scoop你")
        self.tap_node(self.text("Appearance", "Button"))
        self.click("gallery-style")
        self.tap_node(self.text("Material"))
        self.wait_value("Material")
        assert not any(n.get("text") == "shadcn" for n in self.layout()), (
            "style popup remained open"
        )
        self.wait_value("Current value: Scoop你")
        self.capture("material-input")
        self.tap_node(self.text("Dark theme", "Button"))
        self.wait_value("Light theme")
        self.capture("dark-input")
        self.tap_node(self.text("Switch to RTL", "Button"))
        self.wait_value("Switch to LTR")
        self.capture("rtl-input")
        self.tap_node(self.text("Switch to LTR", "Button"))
        self.tap_node(self.text("Light theme", "Button"))
        self.tap_node(self.text("Appearance", "Button"))
        self.click("gallery-back")
        self.click("gallery-entry-Liquid Glass")
        self.node("glass-material-Liquid")
        self.click("glass-material-Liquid")
        time.sleep(0.4)
        before = self.capture("glass", "glass-backdrop")
        self.click("glass-scroll")
        time.sleep(0.4)
        assert self.capture("glass-scrolled", "glass-backdrop") != before, (
            "glass background did not update"
        )
        self.shell("background", "uitest", "uiInput", "keyEvent", "Home")
        self.shell("foreground", "aa", "start", "-b", self.bundle, "-a", "EntryAbility")
        self.node("glass-material-Liquid")
        self.click("gallery-back")
        self.click("gallery-entry-Input")
        self.wait_value("Current value: Scoop你")
        print(
            "Passed Gallery navigation, button, real Chinese input, themes, RTL, glass and model lifetime",
            flush=True,
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("tool", "scoop", "sysroot", "tools-root", "project", "work-dir"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--device", required=True)
    args = parser.parse_args()
    args.work_dir.mkdir(parents=True, exist_ok=True)
    validation = GalleryValidation(args, args.project.resolve())
    try:
        validation.run()
    finally:
        validation.command("uninstall", [*validation.hdc, "uninstall", validation.bundle])
        validation.shell("remove-layout", "rm", "-f", validation.remote_layout)


if __name__ == "__main__":
    main()

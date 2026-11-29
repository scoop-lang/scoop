#!/usr/bin/env python3
"""Exercise the real Harmony input method and mobile editing services."""

import argparse
import importlib.util
import json
import re
import shutil
import subprocess
import tempfile
import time
from pathlib import Path

UI_SOURCE = Path(__file__).parents[1] / "ui/verify.py"
SPEC = importlib.util.spec_from_file_location("ui_verification", UI_SOURCE)
UI = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(UI)


class InputValidation(UI.UiValidation):
    def prepare(self):
        super().prepare()
        self.bundle = "dev.scoop.hmosinput"
        for path in self.project.rglob("*.json5"):
            path.write_text(path.read_text().replace("dev.scoop.hmosui", self.bundle))
        manifest = self.project / "Cone.toml"
        manifest.write_text(
            manifest.read_text()
            .replace("hmosui", "hmosinput")
            .replace('path = "native/accessibility.cpp"', 'path = "native/ime.cpp"')
        )
        (self.project / "native/accessibility.cpp").unlink()
        sources = Path(__file__).parent
        native = self.host / "entry/src/main/cpp"
        shutil.copyfile(sources / "app.scoop", self.source)
        shutil.copyfile(sources / "ime.cpp", self.project / "native/ime.cpp")
        shutil.copyfile(sources / "bridge.cpp", native / "bridge.cpp")
        shutil.copyfile(sources / "Index.ets", self.host / "entry/src/main/ets/pages/Index.ets")
        declarations = native / "types/libscoop_bridge/index.d.ts"
        declarations.write_text(
            declarations.read_text()
            + "export const key: (code: number, pressed: number, unicode: number, flags: number) => string;\n"
            + "export const keyboard: (state: number, x: number, y: number, width: number, height: number) => string;\n"
        )
        ability = self.host / "entry/src/main/ets/entryability/EntryAbility.ets"
        ability.write_text(
            "import Want from '@ohos.app.ability.Want';\n"
            + ability.read_text().replace(
                "export default class EntryAbility extends UIAbility {",
                "export default class EntryAbility extends UIAbility {\n"
                "  onNewWant(want: Want): void {\n"
                "    const command = want.parameters?.scoopTest;\n"
                "    if (typeof command === 'number') { bridge.action(2, command); }\n"
                "  }\n",
            )
        )
        module = self.host / "entry/src/main/module.json5"
        data = json.loads(module.read_text())
        data["module"]["requestPermissions"].append({"name": "ohos.permission.VIBRATE"})
        data["module"]["requestPermissions"].append(
            {
                "name": "ohos.permission.READ_PASTEBOARD",
                "reason": "$string:clipboard_reason",
                "usedScene": {"abilities": ["EntryAbility"], "when": "inuse"},
            }
        )
        data["module"]["abilities"][0]["launchType"] = "singleton"
        module.write_text(json.dumps(data, indent=2) + "\n")
        (self.host / "entry/src/main/resources/base/element/string.json").write_text(
            json.dumps(
                {
                    "string": [
                        {
                            "name": "clipboard_reason",
                            "value": "Read text copied by the Scoop input test.",
                        }
                    ]
                }
            )
            + "\n"
        )

    def report(self):
        text = self.wait_text("report")["text"]
        numbers = {key: float(value) for key, value in re.findall(r"(\w+)=(-?\d+(?:\.\d+)?)", text)}
        numbers["text"] = text.partition(";text=")[2]
        numbers["destination"] = text.partition(";destination=")[2].partition(";text=")[0]
        numbers["raw"] = text
        numbers["haptic"] = re.search(r"haptic=(\w+)", text).group(1)
        numbers["key"] = re.search(r" key=(\S*)", text).group(1)
        return numbers

    def control(self, code):
        self.shell(
            f"command-{code}",
            "aa",
            "start",
            "-b",
            self.bundle,
            "-a",
            "EntryAbility",
            "--pi",
            "scoopTest",
            str(code),
        )
        time.sleep(0.4)
        return self.report()

    def expect(self, predicate, description, timeout=15):
        end = time.monotonic() + timeout
        value = self.report()
        while not predicate(value) and time.monotonic() < end:
            time.sleep(0.2)
            value = self.report()
        assert predicate(value), (description, value)
        print(description, value["raw"], flush=True)
        return value

    def verify_native(self):
        self.control(1)
        self.expect(lambda x: x["active"] == 1 and x["text"] == "A😀é", "Unicode document")
        self.control(101)
        self.expect(lambda x: x["text"] == "A😀", "Combining grapheme deletion")
        self.control(101)
        self.expect(lambda x: x["text"] == "A", "Emoji grapheme deletion")
        self.control(2)
        self.control(106)
        self.control(107)
        self.expect(lambda x: x["text"] == "A😀B", "UTF-16 queries and invalid split range")
        self.control(103)
        self.expect(lambda x: x["anchor"] == 5 and x["cursor"] == 1, "Reversed UTF-16 selection")
        self.control(104)
        self.expect(lambda x: x["text"] == "A好B", "Selected emoji replacement")
        self.control(3)
        self.control(105)
        self.expect(
            lambda x: x["text"] == "你" and x["composing"] == 0, "Queued preview acceptance"
        )
        self.control(4)
        self.expect(lambda x: x["bytes"] == 10000, "Long native document")
        self.control(108)
        self.control(3)

    def tap(self, x, y):
        self.shell("tap", "uitest", "uiInput", "click", str(x), str(y))

    def key(self, *codes):
        self.shell("key", "uitest", "uiInput", "keyEvent", *(str(code) for code in codes))

    def text_node(self, text):
        return next(node for node in self.layout() if node.get("text") == text)

    def tap_node(self, node):
        left, top, right, bottom = map(int, re.findall(r"-?\d+", node["origBounds"]))
        self.tap((left + right) // 2, (top + bottom) // 2)

    def capture(self, name):
        remote = f"/data/local/tmp/scoop-input-{name}.png"
        local = self.work / f"{name}.png"
        self.shell("screen", "uitest", "screenCap", "-p", remote)
        self.command("receive-screen", [*self.hdc, "file", "recv", remote, local])
        self.shell("remove-screen", "rm", "-f", remote)
        return local

    def pinyin(self, before, size):
        # The documented emulator profile uses Xiaoyi's Chinese QWERTY layout.
        # These are actual key/candidate taps, not committed-text injection.
        self.tap(889, 2370)
        self.tap(950, 2000)
        composing = self.report()
        assert composing["bytes"] == before["bytes"], composing
        assert composing["inserts"] == before["inserts"], composing
        self.capture("ime-candidates")
        self.tap(111, 1820)
        committed = self.expect(
            lambda x: x["bytes"] == size and x["inserts"] == before["inserts"] + 1,
            "Real pinyin candidate committed once",
        )
        assert committed["composing"] == 0, committed
        assert self.report()["inserts"] == committed["inserts"]

    def verify_ime(self):
        self.control(3)
        self.click("editor")
        before = self.expect(lambda x: x["keyboard"] == 3, "Actual software keyboard overlap")
        with UI.Image.open(self.capture("keyboard")) as picture:
            assert picture.size == (1280, 2832), "Use the documented emulator/IME profile"
        assert before["overlap"] > 0 and before["keyboardTop"] > 0, before
        self.pinyin(before, 3)
        assert self.report()["text"] == "你"
        self.control(4)
        # Click after the painted end, preserving the long document's end caret.
        self.tap(1160, 1080)
        before = self.expect(
            lambda x: x["keyboard"] == 3 and x["cursor"] == 10000,
            "Long document ready for the real input method",
        )
        self.pinyin(before, 10003)
        self.control(109)

    def verify_keys(self):
        self.control(1)
        self.click("editor")
        before = self.report()
        self.key(2047, 2014)
        value = self.expect(
            lambda x: x["anchor"] == 8 and x["cursor"] == 5,
            "Native Shift+Left selects a combining grapheme",
        )
        assert value["keys"] == before["keys"] + 2, value
        assert value["keyReleases"] == before["keyReleases"] + 2, value
        self.key(2055)
        self.expect(lambda x: x["text"] == "A😀", "Native Backspace removes the selection")
        before = self.report()
        self.control(207)
        value = self.expect(
            lambda x: x["anchor"] == 0 and x["cursor"] == 5,
            "Unicode key API preserves Ctrl+A and repeat",
        )
        assert value["key"] == "a" and value["keyRepeats"] == before["keyRepeats"] + 1
        assert value["text"] == before["text"] and value["inserts"] == before["inserts"]

    def verify_services(self):
        checks = self.report()["clipboard"]
        self.click("clipboard")
        self.expect(
            lambda x: x["clipboard"] == checks + 1, "Permission-backed clipboard read/write"
        )
        self.control(202)
        assert self.report()["haptic"] in {"requested", "unavailable", "unsupported"}
        self.control(3)
        self.click("editor")
        before = self.report()
        self.control(203)
        self.control(204)
        disabled = self.text_node("Copy")
        assert disabled["clickable"] == "false", disabled
        self.tap_node(disabled)
        assert self.report()["menu"] == before["menu"]
        self.control(203)
        before = self.report()
        self.shell("menu-scroll", "uitest", "uiInput", "swipe", "350", "1600", "350", "1000", "600")
        last = self.text_node("Select All")
        assert int(re.findall(r"-?\d+", last["origBounds"])[3]) <= 1733, last
        copy = self.text_node("Copy")
        assert copy["clickable"] == "true", copy
        self.tap_node(copy)
        value = self.expect(lambda x: x["menu"] == before["menu"] + 1, "Native menu invokes once")
        assert value["active"] == 1 and value["retired"] == before["retired"], value
        self.control(205)

    def verify_touch(self):
        # Row positions are from this fixture's accepted layout. Full semantic
        # editing/scrolling coverage belongs to the accessibility host test.
        before = self.report()
        self.tap(640, 1450)
        value = self.expect(lambda x: x["active"] == 0, "Tap blurs the editor")
        assert value["clicks"] == before["clicks"] + 1, value
        self.shell("scroll", "uitest", "uiInput", "swipe", "640", "2200", "640", "1500", "700")
        scrolled = self.expect(lambda x: x["scroll"] > 100, "Touch scroll takes over the press")
        assert scrolled["clicks"] == value["clicks"], scrolled
        self.shell(
            "two-contacts",
            "uinput",
            "-T",
            "-m",
            "400",
            "2200",
            "400",
            "1800",
            "800",
            "2200",
            "800",
            "1800",
        )
        multiple = self.expect(
            lambda x: x["maxContacts"] >= 2 and x["liveContacts"] == 0,
            "Two native contacts retire independently",
        )
        assert multiple["clicks"] == scrolled["clicks"], multiple
        self.control(7)
        before = self.report()
        self.tap(640, 2460)
        shown = self.expect(
            lambda x: x["keyboard"] == 3 and x["scroll"] > before["scroll"] + 100,
            "Focused lower editor scrolls above the real keyboard",
        )
        self.capture("keyboard-reveal")
        self.control(209)
        floating = self.report()
        assert floating["keyboardLeft"] == 200 and floating["keyboardWidth"] == 60, floating
        assert floating["overlap"] == 50 and shown["keyboardWidth"] > 60, floating
        self.tap(640, 1450)
        self.expect(lambda x: x["active"] == 0, "Retire lower editor")
        for attempt in range(3):
            self.control(6)
            before = self.report()
            self.shell(
                "text-drag", "uitest", "uiInput", "swipe", "245", "1080", "400", "1300", "1000"
            )
            moved = self.expect(
                lambda x, expected=before["drags"] + 1: (
                    x["drags"] == expected and x["destination"] == "Move me"
                ),
                f"Selected text moves to another real Input ({attempt + 1}/3)",
            )
            assert moved["text"] == "" and moved["dropped"] == before["dropped"] + 1, moved

    def verify_cancel(self):
        self.tap(640, 1450)
        before = self.report()
        with (self.work / "held-contact.log").open("w") as output:
            contact = subprocess.Popen(
                [
                    *map(str, self.hdc),
                    "shell",
                    "uinput",
                    "-T",
                    "-m",
                    "450",
                    "1500",
                    "450",
                    "1550",
                    "-k",
                    "4000",
                    "600",
                ],
                stdout=output,
                stderr=subprocess.STDOUT,
            )
            try:
                self.expect(lambda x: x["liveContacts"] > 0, "Hold an actual contact", timeout=3)
                self.key("Home")
                contact.wait(timeout=8)
            finally:
                if contact.poll() is None:
                    contact.terminate()
                    contact.wait(timeout=3)
        self.shell("foreground", "aa", "start", "-b", self.bundle, "-a", "EntryAbility")
        cancelled = self.expect(
            lambda x: x["liveContacts"] == 0 and x["cancels"] > before["cancels"],
            "Background cancels the held contact",
        )
        assert cancelled["clicks"] == before["clicks"], cancelled

    def verify_lifetime(self):
        self.control(1)
        self.click("editor")
        self.control(208)
        before = self.report()
        self.click("recreate")
        value = self.expect(
            lambda x: x["keySynthetic"] > before["keySynthetic"],
            "Rebinding releases held keys synthetically",
        )
        assert value["text"] == "A😀é" and value["closed"] == 0, value
        self.control(4)
        self.click("close")
        self.expect(
            lambda x: x["closed"] == 1 and x["active"] == 0 and x["attached"] == x["retired"],
            "Closing retires every native input proxy",
        )

    def verify_interactive(self):
        self.verify_ime()
        self.verify_keys()
        self.verify_services()
        self.verify_touch()
        self.verify_cancel()
        self.verify_lifetime()

    def verify_without_haptic_permission(self):
        module = self.host / "entry/src/main/module.json5"
        data = json.loads(module.read_text())
        data["module"]["requestPermissions"] = [
            entry
            for entry in data["module"]["requestPermissions"]
            if entry["name"] != "ohos.permission.VIBRATE"
        ]
        module.write_text(json.dumps(data, indent=2) + "\n")
        self.tool("build-no-vibrate", "build", self.project, "--profile", "release", "--no-sign")
        self.command("uninstall-permitted", [*self.hdc, "uninstall", self.bundle])
        self.install("input-no-vibrate")
        self.wait_text("report")
        for _ in range(3):
            value = self.control(202)
            assert value["haptic"] == "unavailable" and value["closed"] == 0, value
        self.control(1)
        self.control(101)
        self.expect(
            lambda x: x["text"] == "A😀" and x["closed"] == 0,
            "Missing vibration permission preserves the input session",
        )
        self.click("close")
        self.expect(lambda x: x["closed"] == 1, "Unpermitted input session closes normally")

    def run(self):
        self.prepare()
        self.tool("build", "build", self.project, "--profile", "release", "--no-sign")
        self.install("input")
        self.wait_text("report")
        self.verify_native()
        self.verify_interactive()
        self.verify_without_haptic_permission()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("tool", "scoop", "sysroot", "tools-root", "work-dir"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--device", required=True)
    args = parser.parse_args()
    args.work_dir.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="input-", dir=args.work_dir) as temporary:
        validation = InputValidation(args, Path(temporary) / "Input")
        try:
            validation.run()
        finally:
            validation.command("uninstall", [*validation.hdc, "uninstall", validation.bundle])
            validation.shell("remove-layout", "rm", "-f", validation.remote_layout)


if __name__ == "__main__":
    main()

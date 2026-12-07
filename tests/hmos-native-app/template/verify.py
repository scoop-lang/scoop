#!/usr/bin/env python3
"""Build and exercise the delivered UI template using the selected installed sysroot."""

import argparse
import importlib.util
import re
import tempfile
import time
import zipfile
from pathlib import Path

SOURCE = Path(__file__).parents[1] / "ui/verify.py"
SPEC = importlib.util.spec_from_file_location("ui_verification", SOURCE)
UI = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(UI)


def replace(source, old, new):
    assert source.count(old) == 1, old
    return source.replace(old, new)


class TemplateValidation(UI.UiValidation):
    def prepare(self):
        self.bundle = "dev.scoop.hmostemplate"
        self.tool(
            "new",
            "new",
            self.project,
            "--group",
            "dev.scoop",
            "--name",
            "hmostemplate",
            "--template",
            "ui",
        )
        # Trigger real configuration and view changes without adding test controls to the template.
        ability = self.host / "entry/src/main/ets/entryability/EntryAbility.ets"
        code = (
            "import Want from '@ohos.app.ability.Want';\nimport ConfigurationConstant from '@ohos.app.ability.ConfigurationConstant';\n"
            + ability.read_text()
        )
        code = replace(
            code,
            "  onForeground(): void {",
            """
  onNewWant(want: Want): void {
    const command = want.parameters?.scoopTest;
    const application = this.context.getApplicationContext();
    if (command === 5) { application.setFontSizeScale(1.6); }
    if (command === 6) { application.setFontSizeScale(1); }
    if (command === 7) { application.setColorMode(ConfigurationConstant.ColorMode.COLOR_MODE_DARK); }
    if (command === 8) { application.setColorMode(ConfigurationConstant.ColorMode.COLOR_MODE_LIGHT); }
    if (command === 9) { application.setLanguage('ar-SA'); }
    if (command === 10) { application.setLanguage('zh-Hans-CN'); }
    if (typeof command === 'number') { AppStorage.setOrCreate('scoopTest', command); }
  }

  onForeground(): void {""",
        )
        ability.write_text(code)
        page = self.host / "entry/src/main/ets/pages/Index.ets"
        code = "import window from '@ohos.window';\n" + page.read_text()
        code = replace(
            code,
            "  private host?: HostWindow;",
            """
  private host?: HostWindow;
  @StorageProp('scoopTest') @Watch('testCommand') command: number = 0;
  @State visible: boolean = true;
  @State narrow: boolean = false;
  private landscape: boolean = false;
  testCommand(): void {
    if (this.command === 1 || this.command === 2) {
      if (this.command === 2) { bridge.close(); }
      this.visible = false;
      setTimeout(() => { this.visible = true; }, 300);
    }
    if (this.command === 3) { this.narrow = !this.narrow; }
    if (this.command === 4 || this.command === 11) {
      this.landscape = !this.landscape;
      window.getLastWindow(this.getUIContext().getHostContext()).then((native: window.Window) => {
        native.setPreferredOrientation(this.landscape ? window.Orientation.LANDSCAPE : window.Orientation.PORTRAIT);
      });
    }
  }""",
        )
        code = replace(code, "      XComponent(", "      if (this.visible) {\n      XComponent(")
        code = replace(
            code,
            ".id('scoop-surface').width('100%')",
            ".id('scoop-surface').width(this.narrow ? '70%' : '100%')",
        )
        code = replace(
            code,
            "        .onDestroy(() => { bridge.unbind(); })",
            "        .onDestroy(() => { bridge.unbind(); })\n      }",
        )
        page.write_text(code)

    def control(self, command):
        self.shell(
            f"command-{command}",
            "aa",
            "start",
            "-b",
            self.bundle,
            "-a",
            "EntryAbility",
            "--pi",
            "scoopTest",
            str(command),
        )

    def bounds(self, key):
        return tuple(map(int, re.findall(r"-?\d+", self.node(key)["origBounds"])))

    def capture(self, name):
        remote = "/data/local/tmp/scoop-template.png"
        local = self.work / f"{name}.png"
        self.shell("screen", "uitest", "screenCap", "-p", remote)
        self.command("receive-screen", [*self.hdc, "file", "recv", remote, local])
        self.shell("remove-screen", "rm", "-f", remote)
        with UI.Image.open(local) as picture:
            colors = picture.convert("RGB").crop(self.bounds("scoop-surface")).getcolors(1_000_000)
        assert colors and len(colors) > 32, "template did not draw its actual controls"
        return local

    def increment_to(self, count):
        self.click("increment")
        self.wait_text("count", f"Count {count}")

    def verify(self):
        self.wait_text("count", "Count 0")
        self.capture("initial")
        self.increment_to(1)
        self.shell("background", "uitest", "uiInput", "keyEvent", "Home")
        self.shell("foreground", "aa", "start", "-b", self.bundle, "-a", "EntryAbility")
        self.wait_text("count", "Count 1")
        self.control(1)
        time.sleep(0.7)
        self.increment_to(2)
        self.control(2)
        time.sleep(0.7)
        self.increment_to(3)
        before = self.bounds("scoop-surface")
        self.control(3)
        time.sleep(0.5)
        after = self.bounds("scoop-surface")
        assert after[2] - after[0] < before[2] - before[0], (before, after)
        self.increment_to(4)
        self.control(4)
        time.sleep(0.8)
        rotated = self.bounds("scoop-surface")
        assert rotated[2] - rotated[0] > after[2] - after[0], (after, rotated)
        self.increment_to(5)
        self.control(11)
        time.sleep(0.8)
        small = self.bounds("increment")
        self.control(5)
        time.sleep(0.8)
        large = self.bounds("increment")
        assert large[3] - large[1] > small[3] - small[1], (small, large)
        self.increment_to(6)
        self.capture("large-text")
        self.control(6)
        self.control(7)
        time.sleep(0.8)
        self.capture("dark")
        self.control(9)
        time.sleep(0.8)
        self.increment_to(7)
        self.capture("rtl")
        self.control(10)
        self.control(8)
        self.wait_text("count", "Count 7")
        with zipfile.ZipFile(self.hap) as hap:
            libraries = {name for name in hap.namelist() if name.endswith(".so")}
        assert libraries == {
            "libs/arm64-v8a/libscoop_app.so",
            "libs/arm64-v8a/libscoop_bridge.so",
            "libs/arm64-v8a/libc++_shared.so",
        }, libraries
        library = self.host / "entry/libs/arm64-v8a/libscoop_app.so"
        modified = library.stat().st_mtime_ns
        self.tool("unchanged", "build", self.project, "--profile", "release", "--no-sign")
        assert library.stat().st_mtime_ns == modified, "unchanged UI library was rebuilt"
        print(
            "Passed generated UI, native libraries, clicks, lifecycle, rotation, font scale, RTL and reuse",
            flush=True,
        )

    def run(self):
        self.prepare()
        self.tool(
            "run",
            "run",
            self.project,
            "--profile",
            "release",
            "--no-sign",
            "--device",
            self.args.device,
        )
        self.verify()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("tool", "scoop", "sysroot", "tools-root", "work-dir"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--device", required=True)
    args = parser.parse_args()
    args.work_dir.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="template-", dir=args.work_dir) as temporary:
        validation = TemplateValidation(args, Path(temporary) / "App")
        try:
            validation.run()
        finally:
            validation.command("uninstall", [*validation.hdc, "uninstall", validation.bundle])
            validation.shell("remove-layout", "rm", "-f", validation.remote_layout)


if __name__ == "__main__":
    main()

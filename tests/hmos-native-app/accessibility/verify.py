#!/usr/bin/env python3
"""Verify the complete native semantics tree and live Harmony configuration."""

import argparse
import importlib.util
import re
import shutil
import tempfile
import time
from pathlib import Path

SOURCE = Path(__file__).parents[1] / "input/verify.py"
SPEC = importlib.util.spec_from_file_location("input_verification", SOURCE)
INPUT = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(INPUT)


def replace(source, old, new):
    assert source.count(old) == 1, old
    return source.replace(old, new)


class AccessibilityValidation(INPUT.InputValidation):
    def prepare(self):
        super().prepare()
        sources = Path(__file__).parent
        shutil.copyfile(sources / "probe.cpp", self.project / "native/accessibility.cpp")
        shutil.copyfile(sources / "support.scoop", self.project / "src/support.scoop")
        manifest = self.project / "Cone.toml"
        manifest.write_text(
            manifest.read_text().replace(
                "[dependencies]",
                "[dependencies]\n"
                + "".join(
                    f'"scoop:scoop.ui.style.{name}" = "0.1.0"\n'
                    for name in ("macos", "material", "fluent", "liquidglass")
                ),
            )
            + '\n[[native.sources]]\npath = "native/accessibility.cpp"\n'
        )
        source = self.source.read_text().replace(
            "import scoop.window.*",
            "import scoop.window.*\nimport scoop.window.Theme as WindowTheme",
        )
        source = replace(
            source,
            "val theme = ThemeSource(shadcnTheme())",
            """val environment = state(TestEnvironment())
    var themeKind = 0
    val theme = ThemeSource(testTheme(0, environment.value))""",
        )
        source = replace(
            source,
            "val model = this.model",
            """val model = this.model
        val environment = model.environment.value""",
        )
        source = replace(source, "return makeFrame(", "return direction(makeFrame(")
        source = replace(
            source,
            "padding = Insets.all(12.0)",
            """padding = Insets.all(12.0)
                label(if (environment.rtl) "مرحبا 中文 😀" else "中文 adaptation 😀") {
                    semantics = ComponentSemantics(automationId = Some("languageLabel"))
                }""",
        )
        source = replace(
            source,
            "background(Some(Paint(Color(1.0, 1.0, 1.0))))",
            """background(Some(Paint(model.theme.current.value.tokens.palette.background.background)))""",
        )
        source = replace(
            source,
            "\n        }\n    }\n}\n\nprivate class State",
            """
        }, if (environment.rtl) LayoutDirection.Rtl else LayoutDirection.Ltr)
    }
}

private class State""",
        )
        source = replace(
            source,
            "val destination = TextEditorState()",
            'val destination = TextEditorState("secret😀")',
        )
        source = replace(
            source,
            'label = "Destination"',
            'label = "Protected"\n                    protectedText = true',
        )
        source = replace(
            source,
            "focused = foreground, viewport = viewport, screenOrigin = origin",
            """focused = foreground, viewport = viewport, screenOrigin = origin,
                        textScaleFactor = environment.value.textScale,
                        reduceMotion = Some(environment.value.reduced),
                        theme = if (environment.value.dark) WindowTheme.Dark else WindowTheme.Light,
                        safeAreaInsets = environment.value.insets""",
        )
        source = replace(
            source,
            '1 -> reset("A😀é")',
            """301, 302, 303, 304, 305, 306, 307, 308, 309, 310, 311, 312, 313, 314, 315 -> @Unsafe { axAction(code) }
            400, 401, 402, 403, 404 -> {
                themeKind = code - 400
                theme.current.value = testTheme(themeKind, environment.value)
            }
            1 -> reset("A😀é")""",
        )
        source = replace(
            source,
            "20 -> {",
            """22 -> {
                environment.value = readEnvironment(component!!.cast<ConfigurationInput>().load())
                theme.current.value = testTheme(themeKind, environment.value)
                update()
            }
            20 -> {""",
        )
        source = replace(
            source,
            'val text = f"changes=',
            """val text = f"axStatus=${axMetric(0)} axDone=${axMetric(1)} axCursor=${axMetric(2)} axFocus=${axMetric(3)} axEditor=${axMetric(4)} textScale=${environment.value.textScale} dark=${if(environment.value.dark) 1L else 0L} rtl=${if(environment.value.rtl) 1L else 0L} reduced=${if(environment.value.reduced) 1L else 0L} theme=${themeKind} topInset=${environment.value.insets.top} changes=""",
        )
        self.source.write_text(source)
        self.command(
            "format", [self.args.scoop, "fmt", self.source, self.project / "src/support.scoop"]
        )

        native = self.host / "entry/src/main/cpp"
        bridge = native / "bridge.cpp"
        code = replace(
            bridge.read_text(),
            "napi_value exports(",
            (sources / "configuration.cpp.inc").read_text() + "\nnapi_value exports(",
        )
        code = replace(
            code,
            "const napi_property_descriptor properties[] = {",
            """const napi_property_descriptor properties[] = {
      {"configuration", nullptr, configuration, nullptr, nullptr, nullptr, napi_default, nullptr},""",
        )
        code = replace(code, "env, object, 4, properties", "env, object, 5, properties")
        bridge.write_text(code)
        declarations = native / "types/libscoop_bridge/index.d.ts"
        declarations.write_text(
            declarations.read_text()
            + "export const configuration: (scale: number, dark: boolean, reduced: boolean, rtl: boolean, language: string, top: number, left: number, bottom: number, right: number) => string;\n"
        )

        page = self.host / "entry/src/main/ets/pages/Index.ets"
        code = """import { Configuration } from '@ohos.app.ability.Configuration';
import common from '@ohos.app.ability.common';
import i18n from '@ohos.i18n';
import accessibility from '@ohos.accessibility';
import ConfigurationConstant from '@ohos.app.ability.ConfigurationConstant';
""" + page.read_text()
        code = replace(
            code,
            "  refresh(): void {",
            (sources / "configuration.ets.inc").read_text() + "\n  refresh(): void {",
        )
        code = replace(
            code,
            "this.hostWindow.on('keyboardDidShow'",
            """this.hostWindow.on('avoidAreaChange', this.avoidChanged);
    this.publishConfiguration();
    this.hostWindow.on('keyboardDidShow'""",
        )
        code = replace(
            code,
            "this.observeWindow();",
            """this.reduced = accessibility.isAnimationReduceEnabledSync();
    accessibility.onAnimationReduceStateChange(this.reducedChanged);
    this.observeWindow();""",
        )
        code = replace(
            code,
            "clearInterval(this.timer);",
            """clearInterval(this.timer);
    accessibility.offAnimationReduceStateChange(this.reducedChanged);
    this.hostWindow?.off('avoidAreaChange', this.avoidChanged);""",
        )
        code = replace(
            code,
            "bridge.action(9, this.surfaceWidth, this.surfaceHeight);",
            """bridge.action(9, this.surfaceWidth, this.surfaceHeight);
            this.publishConfiguration();""",
        )
        page.write_text(code)
        ability = self.host / "entry/src/main/ets/entryability/EntryAbility.ets"
        code = (
            "import { Configuration } from '@ohos.app.ability.Configuration';\nimport ConfigurationConstant from '@ohos.app.ability.ConfigurationConstant';\n"
            + ability.read_text()
        )
        code = replace(
            code,
            "export default class EntryAbility extends UIAbility {",
            """export default class EntryAbility extends UIAbility {
  onConfigurationUpdate(config: Configuration): void {
    AppStorage.setOrCreate<Configuration>('scoopConfiguration', config);
    AppStorage.setOrCreate('scoopConfigurationRevision', (AppStorage.get<number>('scoopConfigurationRevision') ?? 0) + 1);
  }""",
        )
        code = replace(
            code,
            "const command = want.parameters?.scoopTest;",
            """const setting = want.parameters?.scoopHost;
    const application = this.context.getApplicationContext();
    if (setting === 1) { application.setFontSizeScale(1.6); }
    if (setting === 2) { application.setFontSizeScale(1); }
    if (setting === 3) { application.setColorMode(ConfigurationConstant.ColorMode.COLOR_MODE_DARK); }
    if (setting === 4) { application.setColorMode(ConfigurationConstant.ColorMode.COLOR_MODE_LIGHT); }
    if (setting === 5) { application.setLanguage('ar-SA'); }
    if (setting === 6) { application.setLanguage('zh-Hans-CN'); }
    const command = want.parameters?.scoopTest;""",
        )
        ability.write_text(code)

    def action(self, operation, status=0):
        before = self.report()["axDone"]
        self.control(operation)
        value = self.expect(lambda x: x["axDone"] > before, f"Accessibility action {operation}")
        assert value["axStatus"] == status, value
        return value

    def configure(self, setting):
        self.shell(
            f"setting-{setting}",
            "aa",
            "start",
            "-b",
            self.bundle,
            "-a",
            "EntryAbility",
            "--pi",
            "scoopHost",
            str(setting),
        )

    def capture(self, name):
        remote = "/data/local/tmp/scoop-adaptation.png"
        local = self.work / f"{name}.png"
        self.shell("screen", "uitest", "screenCap", "-p", remote)
        self.command("receive-screen", [*self.hdc, "file", "recv", remote, local])
        self.shell("remove-screen", "rm", "-f", remote)
        return local

    def verify(self):
        first = self.report()
        nodes = {item.get("key"): item for item in self.layout()}
        assert {
            "editor",
            "destination",
            "scroll",
            "row1",
            "row2",
            "languageLabel",
        } <= nodes.keys(), nodes.keys()
        assert nodes["destination"]["text"] == "", nodes["destination"]
        assert float(nodes["editor"]["opacity"]) == 1, nodes["editor"]
        assert nodes["scroll"]["scrollable"] == "true", nodes["scroll"]
        editor_id = self.report()["axEditor"]
        self.action(301)
        assert self.action(307)["axFocus"] == 1
        self.action(302)
        self.expect(lambda x: x["text"] == "A😀é", "Accessible set-text")
        self.action(303)
        self.expect(
            lambda x: x["anchor"] == 5 and x["cursor"] == 1, "Accessible reversed UTF-16 selection"
        )
        self.action(304)
        self.expect(lambda x: x["anchor"] == 5 and x["cursor"] == 5, "Accessible cursor")
        self.action(305, -2)
        assert self.action(306)["axCursor"] == 3
        self.action(315, -1)
        self.action(313)
        assert self.action(314)["axFocus"] == 1
        self.click("row1")
        self.action(308)
        self.action(312, -2)
        clicks = self.report()["clicks"]
        self.action(309)
        self.expect(lambda x: x["clicks"] == clicks + 1, "Accessible button activates once")
        self.action(310)
        self.expect(lambda x: x["scroll"] > 0, "Accessible scroll forward")
        self.action(311)
        self.expect(lambda x: x["scroll"] == 0, "Accessible scroll backward")
        assert self.report()["axEditor"] == editor_id, (editor_id, self.report())
        old_bounds = list(map(int, re.findall(r"-?\d+", self.node("row1")["origBounds"])))
        self.configure(1)
        self.expect(
            lambda x: abs(x["textScale"] - 1.6) < 0.01, "Actual application font scale update"
        )
        time.sleep(0.5)
        new_bounds = list(map(int, re.findall(r"-?\d+", self.node("row1")["origBounds"])))
        assert new_bounds[3] - new_bounds[1] > old_bounds[3] - old_bounds[1], (
            old_bounds,
            new_bounds,
        )
        clicks = self.report()["clicks"]
        self.click("row1")
        self.expect(lambda x: x["clicks"] == clicks + 1, "Scaled semantic and touch bounds agree")
        self.capture("font-scale")
        self.configure(2)
        self.expect(lambda x: x["textScale"] == 1, "Restore font scale")
        self.configure(3)
        self.expect(lambda x: x["dark"] == 1, "Actual dark configuration")
        self.capture("dark")
        self.configure(5)
        self.expect(lambda x: x["rtl"] == 1, "Actual Arabic configuration")
        self.capture("rtl")
        self.configure(6)
        self.configure(4)
        self.expect(lambda x: x["rtl"] == 0 and x["dark"] == 0, "Restore language and color")
        images = []
        for kind in range(5):
            self.control(400 + kind)
            self.expect(lambda x, expected=kind: x["theme"] == expected, f"Theme {kind}")
            time.sleep(0.3)
            path = self.capture(f"theme-{kind}")
            bounds = tuple(map(int, re.findall(r"-?\d+", self.node("surface")["origBounds"])))
            with INPUT.UI.Image.open(path) as picture:
                crop = picture.convert("RGB").crop(bounds)
                assert len(crop.getcolors(1_000_000)) > 32, kind
                images.append(crop.tobytes())
        assert len(set(images)) == 5, "themes did not change their rendered pixels"
        self.click("recreate")
        self.expect(lambda x: x["closed"] == 0 and x["text"] == "A😀é", "Recreated adapted view")
        self.node("destination")
        self.node("row1")
        self.click("close")
        self.expect(lambda x: x["closed"] == 1, "Adaptation host closed")
        self.action(302, -1)
        assert first["topInset"] == 0, first

    def run(self):
        self.prepare()
        self.tool("build", "build", self.project, "--profile", "release", "--no-sign")
        self.install("accessibility")
        self.wait_text("report")
        self.verify()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("tool", "scoop", "sysroot", "tools-root", "work-dir"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--device", required=True)
    args = parser.parse_args()
    args.work_dir.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="accessibility-", dir=args.work_dir) as temporary:
        validation = AccessibilityValidation(args, Path(temporary) / "App")
        try:
            validation.run()
        finally:
            validation.command("uninstall", [*validation.hdc, "uninstall", validation.bundle])
            validation.shell("remove-layout", "rm", "-f", validation.remote_layout)


if __name__ == "__main__":
    main()

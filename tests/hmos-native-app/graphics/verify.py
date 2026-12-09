#!/usr/bin/env python3
"""Verify formal Skia, system fonts, SVG and GLES inside a normal unsigned HAP."""

import argparse
import shutil
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tooling/scoop-hmos/tests"))
from verify_device import Validation  # noqa: E402


class GraphicsValidation(Validation):
    def run(self):
        self.bundle = "dev.scoop.hmosgraphics"
        self.tool(
            "new",
            "new",
            self.project,
            "--group",
            "scoop",
            "--name",
            "hmosgraphics",
            "--bundle-id",
            self.bundle,
        )
        shutil.copyfile(Path(__file__).with_name("app.scoop"), self.source)
        shutil.copyfile(
            Path(__file__).with_name("gpu_helpers.scoop"), self.project / "src/gpu_helpers.scoop"
        )
        # Invoke the same test bodies from appInit; @Test registration belongs to executable tests.
        for library, names in (
            (
                "scoop.graphics",
                (
                    "gles.scoop",
                    "gles_context_hmos.scoop",
                    "gpu.scoop",
                    "gpu_images.scoop",
                    "gpu_gles.scoop",
                    "gpu_support.scoop",
                ),
            ),
            ("scoop.graphics.text", ("system_fonts.scoop", "system_fonts_hmos.scoop")),
        ):
            for name in names:
                source = ROOT / "sysroot/libraries/ui/src" / library / "tests" / name
                (self.project / "src" / name).write_text(
                    "".join(
                        line
                        for line in source.read_text(encoding="utf-8").splitlines(keepends=True)
                        if line.strip() != "@Test"
                    ),
                    encoding="utf-8",
                )
        (self.project / "src/data").mkdir()
        shutil.copyfile(
            ROOT / "sysroot/libraries/ui/src/scoop.graphics.text/tests/data/Roboto-Regular.ttf",
            self.project / "src/data/Roboto-Regular.ttf",
        )
        manifest = self.project / "Cone.toml"
        manifest.write_text(
            manifest.read_text(encoding="utf-8")
            + "\n[dependencies]\n"
            + "".join(
                f'"scoop:{name}" = "0.1.0"\n'
                for name in (
                    "scoop.std",
                    "scoop.test",
                    "scoop.platform",
                    "scoop.math",
                    "scoop.charset",
                    "scoop.graphics",
                    "scoop.graphics.text",
                    "scoop.graphics.svg",
                    "scoop.icons.lucide",
                )
            )
            + '\n"scoop.tests:graphics-native" = {path = '
            + '"'
            + (ROOT / "sysroot/libraries/ui/src/scoop.graphics/test-native").as_posix()
            + '"}\n',
            encoding="utf-8",
        )
        self.tool(
            "run-graphics",
            "run",
            self.project,
            "--profile",
            "release",
            "--device",
            self.args.device,
            "--no-sign",
        )
        self.wait_text("scoop-count", "4")
        self.increment(5)
        self.shell("background", "uitest", "uiInput", "keyEvent", "Home")
        self.shell("foreground", "aa", "start", "-b", self.bundle, "-a", "EntryAbility")
        self.wait_text("scoop-count", "5")
        print(
            "Passed 12 shared Cone cases plus HAP raster, SVG, system text, GLES and foreground recovery",
            flush=True,
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tool", type=Path, required=True)
    parser.add_argument("--scoop", type=Path, required=True)
    parser.add_argument("--sysroot", type=Path, required=True)
    parser.add_argument("--tools-root", type=Path, required=True)
    parser.add_argument("--device", required=True)
    parser.add_argument("--work-dir", type=Path, required=True)
    args = parser.parse_args()
    args.work_dir.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="graphics-", dir=args.work_dir) as temporary:
        validation = GraphicsValidation(args, Path(temporary) / "Graphics")
        try:
            validation.run()
        finally:
            validation.command("uninstall", [*validation.hdc, "uninstall", validation.bundle])
            validation.shell("remove-layout", "rm", "-f", validation.remote_layout)


if __name__ == "__main__":
    main()

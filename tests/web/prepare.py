"""Publish the browser example dependencies locally and build standalone Web applications."""

import argparse
import os
import shutil
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
LIBS = ROOT / "sysroot/libraries"
TARGET = "wasm32-unknown-wasmgc"
BASE = ("math", "platform", "text.backend", "charset")
UI = (
    "graphics",
    "graphics.text",
    "graphics.svg",
    "window",
    "surface",
    "ui",
    "icons.lucide",
    "ui.style",
    "ui.style.material",
    "ui.style.shadcn",
    "ui.style.fluent",
    "ui.style.liquidglass",
    "ui.style.macos",
    "ui.component",
)
APPS = {
    "custom": "src/scoop.ui/examples/custom",
    "state": "src/scoop.ui.component/examples/state",
    "editor": "examples/wasm-editor",
    "webgl": "examples/wasm-webgl",
    "gallery": "src/scoop.ui.component/examples/shadcn/web",
    "lifecycle": ROOT / "tests/web/lifecycle",
}


def publish(project):
    subprocess.run(
        ["scoop", "pm", "publish", project, "--registry", "local", "--offline"], check=True
    )


def publish_libraries(work, base, ui):
    # Use the ordinary release selection and staging code. Keep the checkout
    # intact and select the local registry for all staged packages.
    sys.path.insert(0, str(base / "scripts/registry"))
    from release import plan, stage

    ignore = shutil.ignore_patterns("target", "Cone.lock", ".scoop")
    std = work / "std"
    shutil.copytree(base / "src/scoop.std", std, ignore=ignore)
    publish(std)
    for repo, names, source in (("base", BASE, base), ("ui", UI, ui)):
        project = work / repo
        shutil.copytree(source / "src", project / "src", ignore=ignore)
        for file in ("LICENSE-MIT", "LICENSE-APACHE"):
            shutil.copyfile(source / file, project / file)
        (project / "vendor").symlink_to(source / "vendor", target_is_directory=True)
        (project / "Cone.toml").write_text(
            'schema = 1\n[workspace]\nmembers = []\n[registry]\ndefault = "local"\n'
        )
        for part in names:
            name = "scoop." + part
            manifest = tomllib.loads((source / "src" / name / "Cone.toml").read_text())
            version = manifest["cone"]["version"]
            data = plan(source, ROOT, f"scoop/{name}/v{version}")
            if data["targets"] is not None:
                if TARGET not in data["targets"]:
                    raise ValueError(f"{name} does not publish for {TARGET}")
                data["targets"] = [TARGET]
                data["facts"] = {TARGET: data["facts"][TARGET]}
            stage(project, data, ROOT / "sysroot/lib")
            publish(project)


def build_apps(work, output, ui):
    fonts = ui / "src/scoop.graphics.text/tests/data"
    for name, path in APPS.items():
        source = ui / path
        app = work / name
        ignore = shutil.ignore_patterns("target", "Cone.lock", ".scoop")
        if name == "gallery":
            # Preserve the same relative dependency used by the native hosts.
            shutil.copytree(source.parent / "src", app / "src", ignore=ignore)
            app = app / "web"
        shutil.copytree(source, app, ignore=ignore)
        command = [
            "scoop",
            "build",
            "--target",
            TARGET,
            "--release",
            "--offline",
            "--cache-dir",
            work / "cache",
            "--target-dir",
            work / "target",
            app,
            "-o",
            output / (name + ".web"),
        ]
        if name == "webgl":
            command.extend(["--web-resource", fonts / "Roboto-Regular.ttf"])
        if name in ("state", "editor"):
            for font in ("Roboto-Regular.ttf", "NotoSansCJK-VF-subset.otf.ttc"):
                command.extend(["--web-resource", fonts / font])
        if name == "gallery":
            for font in sorted((source / "fonts").glob("Gallery-*")):
                command.extend(["--web-resource", font])
            shutil.copyfile(source / "index.html", output / "gallery.html")
        subprocess.run(command, check=True)
    shutil.copyfile(ui / APPS["editor"] / "index.html", output / "index.html")
    licenses = output / "licenses"
    licenses.mkdir(exist_ok=True)
    for name in ("Roboto-LICENSE.txt", "Noto-LICENSE.txt"):
        shutil.copyfile(fonts / name, licenses / name)
    for notice in (ui / APPS["gallery"] / "fonts").glob("*-LICENSE.txt"):
        shutil.copyfile(notice, licenses / ("Gallery-" + notice.name))
    for source in (ui / "vendor/skia").glob("*LICENSE*"):
        shutil.copyfile(source, licenses / source.name)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--ui-root", type=Path, default=LIBS / "ui")
    parser.add_argument("--base-root", type=Path, default=LIBS / "base")
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as directory:
        work = Path(directory).resolve()
        home = work / "home"
        os.environ.update(
            HOME=str(home),
            XDG_CONFIG_HOME=str(home / ".config"),
            SCOOP_HOME=str(work / "scoop"),
            SCOOP_SYSROOT=str(ROOT / "sysroot"),
        )
        for root in (home / ".config", home / "Library/Application Support"):
            config = root / "scoop/config.toml"
            config.parent.mkdir(parents=True, exist_ok=True)
            config.write_text('[registry]\ndefault = "local"\n')
        ui = args.ui_root.resolve()
        publish_libraries(work, args.base_root.resolve(), ui)
        build_apps(work, output, ui)


if __name__ == "__main__":
    main()

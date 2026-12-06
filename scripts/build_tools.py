#!/usr/bin/env python3
"""Build the shared VSIX and stage the programming skill once per release."""

import json
import shutil
import subprocess
from pathlib import Path

import release_build
from build_support import ROOT, build_lock


def extension_name():
    manifest = json.loads((ROOT / "tooling/vscode-scoop/package.json").read_text(encoding="utf-8"))
    return f"{manifest['name']}-{manifest['version']}.vsix"


def build(args):
    work = args.work_dir / "tools"
    work.mkdir(parents=True, exist_ok=True)
    with build_lock(work / "build.lock"):
        tooling = ROOT / "tooling"
        inputs = [
            Path(__file__),
            tooling / "scoop-programming",
            tooling / "vscode-scoop/package.json",
        ]
        if args.vscode_extension:
            inputs.append(args.vscode_extension.resolve(strict=True))
        else:
            inputs += [
                tooling / ".npmrc",
                tooling / "package.json",
                tooling / "package-lock.json",
                tooling / "tree-sitter-scoop",
                tooling / "vscode-scoop",
            ]
        omitted = shutil.ignore_patterns(
            "node_modules",
            "dist",
            "out",
            "target",
            "build",
            "*.vsix",
            "*.wasm",
            "__pycache__",
            ".DS_Store",
            ".vscode-test",
            "parser.c",
            "grammar.json",
            "node-types.json",
            "tree_sitter",
        )
        current = release_build.file_inputs(inputs, omitted)
        dest = work / "root"
        relative = Path("tooling") / extension_name()
        state = work / "inputs.json"
        if release_build.matches(
            state, current, [dest / relative, dest / "tooling/scoop-programming/SKILL.md"]
        ):
            print("Reusing shared tools", flush=True)
            return dest
        with release_build.stage_directory(dest) as stage:
            extension = stage / relative
            extension.parent.mkdir()
            if args.vscode_extension:
                shutil.copy2(args.vscode_extension, extension)
            else:
                npm = shutil.which("npm")
                if not npm:
                    raise FileNotFoundError("npm is required to build the VS Code extension")
                # npm ci and prepublish write in the source workspace.
                lock = ROOT / "tmp"
                lock.mkdir(exist_ok=True)
                with build_lock(lock / "vscode-build.lock"):
                    subprocess.run([npm, "ci"], cwd=tooling, check=True)
                    subprocess.run(
                        [
                            npm,
                            "run",
                            "package",
                            "--workspace",
                            "scoop-language-support",
                            "--",
                            "--out",
                            str(extension),
                        ],
                        cwd=tooling,
                        check=True,
                    )
            shutil.copytree(tooling / "scoop-programming", stage / "tooling/scoop-programming")
        release_build.save_inputs(state, current)
        return dest


def main():
    parser = release_build.parser(__doc__)
    parser.add_argument("--vscode-extension", type=Path)
    args = parser.parse_args()
    release_build.configure(args)
    build(args)


if __name__ == "__main__":
    main()

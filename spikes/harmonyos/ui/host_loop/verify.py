#!/usr/bin/env python3
"""Verify the installed host-loop probe through its real HAP UI."""

import argparse
import json
import os
import re
import subprocess
import time
from pathlib import Path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tools-root", type=Path, required=True)
    parser.add_argument("--work-dir", type=Path, required=True)
    parser.add_argument("--device", default="127.0.0.1:5555")
    args = parser.parse_args()
    work = args.work_dir.resolve()
    work.mkdir(parents=True, exist_ok=True)
    executable = "hdc.exe" if os.name == "nt" else "hdc"
    hdc = [args.tools_root / "sdk/default/openharmony/toolchains" / executable, "-t", args.device]
    remote = f"/data/local/tmp/scoop-ui-host-loop-{os.getpid()}.json"
    bundle = "dev.scoop.uiresearch"
    sequence = 0

    def command(*arguments):
        nonlocal sequence
        sequence += 1
        result = subprocess.run(
            [str(value) for value in [*hdc, *arguments]],
            capture_output=True,
            text=True,
            timeout=30,
        )
        (work / f"command-{sequence:03d}.log").write_text(result.stdout + result.stderr)
        if result.returncode:
            raise RuntimeError(result.stdout + result.stderr)
        return result.stdout

    def layout():
        command("shell", "uitest", "dumpLayout", "-p", remote, "-b", bundle)
        destination = work / "layout.json"
        command("file", "recv", remote, destination)
        nodes = {}

        def visit(node):
            attributes = node["attributes"]
            if attributes.get("key"):
                nodes[attributes["key"]] = attributes
            for child in node.get("children", []):
                visit(child)

        visit(json.loads(destination.read_text()))
        return nodes

    def click(key):
        bounds = layout()[key]["origBounds"]
        left, top, right, bottom = map(int, re.findall(r"-?\d+", bounds))
        command("shell", "uitest", "uiInput", "click", (left + right) // 2, (top + bottom) // 2)

    def wait_report(**expected):
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            nodes = layout()
            output = nodes.get("scoop-ui-report", {}).get("text", "")
            values = {key: int(value) for key, value in re.findall(r"\b(\w+)=(-?\d+)", output)}
            if all(values.get(key) == value for key, value in expected.items()):
                return values, output, nodes
            time.sleep(0.25)
        raise RuntimeError(f"report did not reach {expected}: {output}")

    def check(condition, message):
        if not condition:
            raise RuntimeError(message)

    records = {}
    try:
        command("shell", "aa", "force-stop", bundle)
        command("shell", "aa", "start", "-b", bundle, "-a", "EntryAbility")
        initial, records["initial"], _ = wait_report(
            frames=1, dispatches=1, polls=1, poll_closed=1, created=1
        )
        check(initial["owner"] > 0 and initial["vsync"] > 0, "callback thread IDs missing")
        for key in ("dispatch", "poll", "surface"):
            check(initial[key] == initial["owner"], f"{key} callback did not run on the owner")
        for key in ("setup", "request", "font_error"):
            check(initial[key] == 0, f"{key} failed")
        check("context=0/1" in records["initial"], "UIContext conversion failed")
        check("accessibility=0/1" in records["initial"], "accessibility provider unavailable")
        check(initial["languages"] > 0 and initial["aliases"] > 0, "font configuration empty")
        time.sleep(1)
        click("scoop-ui-refresh")
        _, records["idle"], _ = wait_report(frames=1, dispatches=1, polls=1)
        click("scoop-increment")
        click("scoop-ui-frame")
        _, records["second_frame"], nodes = wait_report(frames=2, dispatches=2)
        check(nodes["scoop-count"]["text"] == "1", "Scoop native-app counter failed")
        click("scoop-ui-toggle")
        removed, records["destroyed"], _ = wait_report(created=1, destroyed=1)
        check(removed["destroy"] == initial["owner"], "surface destruction changed thread")
        click("scoop-ui-toggle")
        rebuilt, records["recreated"], nodes = wait_report(
            created=2, destroyed=1, frames=3, dispatches=3, polls=1, poll_closed=1
        )
        check(rebuilt["surface"] == initial["owner"], "surface recreation changed thread")
        check(nodes["scoop-count"]["text"] == "1", "surface recreation reset Scoop state")
        (work / "result.json").write_text(json.dumps(records, ensure_ascii=False, indent=2) + "\n")
        print(json.dumps(records, ensure_ascii=False, indent=2))
        print("scoop-hmos-ui-host-loop-ok")
    finally:
        command("shell", "rm", "-f", remote)


if __name__ == "__main__":
    main()

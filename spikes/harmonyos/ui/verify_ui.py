#!/usr/bin/env python3
"""Run the native callback probe and exercise the installed XComponent app."""

import argparse
import json
import re
import shlex
import subprocess
import time
from pathlib import Path

APP = "dev.scoop.harmony.probe"
REMOTE = "/data/local/tmp/scoop-harmonyos-ui-probe"
FRAME = re.compile(r"scoop-frame-ok frame=(\d+) count=(\d+) size=(\d+),(\d+) scale=([\d.]+)")
TOUCH = re.compile(r"scoop-touch action=(\d+) x=[\d.-]+ y=[\d.-]+ count=(\d+) moved=(\d+)")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tools-root", required=True, type=Path)
    parser.add_argument("--work-dir", required=True, type=Path)
    parser.add_argument("--device", default="127.0.0.1:5555")
    args = parser.parse_args()
    work = args.work_dir.resolve()
    logs = work / "logs"
    logs.mkdir(parents=True, exist_ok=True)
    hdc = args.tools_root.resolve() / "sdk/default/openharmony/toolchains/hdc"

    def run(*arguments):
        command = [str(hdc), "-t", args.device, *map(str, arguments)]
        result = subprocess.run(
            command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=45
        )
        with (logs / "ui-device.log").open("a") as log:
            log.write(shlex.join(command) + "\n" + result.stdout + "\n")
        result.check_returncode()
        return result.stdout

    def shell(*arguments):
        return run("shell", shlex.join(list(map(str, arguments))))

    def require(condition, message):
        if not condition:
            raise RuntimeError(message)

    def wait_for(condition, message):
        deadline = time.monotonic() + 12
        while time.monotonic() < deadline:
            value = condition()
            if value:
                return value
            time.sleep(0.3)
        raise RuntimeError(message)

    shell("mkdir", "-p", REMOTE)
    for name in ("check-callback", "libscoop_callback.so"):
        run("file", "send", work / name, REMOTE + "/" + name)
    shell("chmod", "700", REMOTE + "/check-callback")
    callback = shell(
        "timeout",
        "12",
        "env",
        "SCOOP_GC_STRESS_MOVE=1",
        REMOTE + "/check-callback",
        REMOTE + "/libscoop_callback.so",
    )
    require(
        "scoop-ohos-native-app-moving-gc-ok callbacks=8" in callback,
        "The bounded callback moving-GC probe failed: " + callback,
    )
    print("Native-app callbacks: 8 moving-GC calls passed", flush=True)

    hap = work / "hap/entry/build/default/outputs/default/entry-default-unsigned.hap"
    installed = run("install", hap)
    require("install bundle successfully" in installed, "HAP installation failed: " + installed)
    shell("aa", "force-stop", APP)
    shell("aa", "start", "-a", "EntryAbility", "-b", APP)
    pid = wait_for(
        lambda: re.fullmatch(r"\d+", shell("pidof", APP).strip()), "The app did not start"
    ).group()

    def app_log():
        output = shell("hilog", "-x", "-T", "ScoopProbe")
        return "\n".join(
            line for line in output.splitlines() if re.match(r"^\S+\s+\S+\s+" + pid + r"\s", line)
        )

    init = wait_for(
        lambda: re.search(
            r"scoop-native-app-init-ok raster=passed utf8=passed charset=passed "
            r"textPixels=(\d+) textLines=(\d+)",
            app_log(),
        ),
        "Raster, text, charset, or native-app initialization failed",
    )
    wait_for(lambda: FRAME.findall(app_log()), "The first frame was not presented")
    time.sleep(0.5)
    initial = FRAME.findall(app_log())[-1]
    require(int(initial[1]) == 0, "A fresh app must start with a zero counter")
    scale = float(initial[4])

    layout_path = REMOTE + "/layout.json"
    shell("uitest", "dumpLayout", "-p", layout_path, "-b", APP)
    run("file", "recv", layout_path, logs / "ui-layout.json")
    layout = json.loads((logs / "ui-layout.json").read_text())

    def nodes(node):
        yield node["attributes"]
        for child in node.get("children", []):
            yield from nodes(child)

    attributes = list(nodes(layout))
    component = next(node for node in attributes if node.get("type") == "XComponent")
    left, top, right, _ = map(int, re.findall(r"\d+", component["origBounds"]))
    x = (left + right) // 2
    y = round(top + 196 * scale)

    def input_and_check(arguments, expected):
        before = len(TOUCH.findall(app_log()))
        shell("uitest", "uiInput", *arguments)

        def released():
            events = TOUCH.findall(app_log())
            return len(events) > before and events[-1][0] == "1"

        wait_for(released, "The touch release was not delivered")
        output = app_log()
        require(int(TOUCH.findall(output)[-1][1]) == expected, "Incorrect counter after input")
        require(int(FRAME.findall(output)[-1][1]) == expected, "The updated counter was not drawn")

    for count in range(1, 4):
        input_and_check(("click", x, y), count)
    input_and_check(("click", x, round(top + 120 * scale)), 3)
    input_and_check(("drag", x, y, x, round(top + 300 * scale), 1000), 3)
    print("Touch: three clicks, outside click, and drag-out cancellation passed", flush=True)

    idle_frame = FRAME.findall(app_log())[-1][0]
    time.sleep(2)
    require(FRAME.findall(app_log())[-1][0] == idle_frame, "Frames continued while idle")
    foregrounds = app_log().count("scoop-foreground")
    shell("uitest", "uiInput", "keyEvent", "Home")
    background = wait_for(
        lambda: re.search(r"scoop-background frames=(\d+)", app_log()),
        "The ability did not enter the background",
    ).group(1)
    time.sleep(2)
    require(FRAME.findall(app_log())[-1][0] == background, "Frames continued in the background")
    shell("aa", "start", "-a", "EntryAbility", "-b", APP)
    wait_for(
        lambda: app_log().count("scoop-foreground") > foregrounds, "The ability did not resume"
    )
    require(shell("pidof", APP).strip() == pid, "The process restarted during background recovery")
    resumed = FRAME.findall(app_log())[-1]
    require(int(resumed[0]) > int(background), "No frame was presented on resume")
    require(int(resumed[1]) == 3, "The counter was lost on resume")
    input_and_check(("click", x, y), 4)
    print(
        "Lifecycle: idle, background, same-process recovery, and resumed input passed", flush=True
    )

    screenshot = REMOTE + "/ui-probe.png"
    shell("uitest", "screenCap", "-p", screenshot)
    run("file", "recv", screenshot, work / "ui-probe.png")
    output = app_log()
    (logs / "ui-app.log").write_text(output + "\n")
    require("failed" not in output and "error=" not in output, "The native host reported an error")
    report = {
        "device": args.device,
        "pid": int(pid),
        "callback_moving_gc_calls": 8,
        "raster": "passed",
        "utf8": "passed",
        "charset": "passed",
        "text_pixels": int(init.group(1)),
        "text_lines": int(init.group(2)),
        "initial_scale": scale,
        "touch": "passed",
        "idle": "passed",
        "background_resume": "passed",
        "final_count": 4,
        "layout_node_types": [node.get("type") for node in attributes],
        "screenshot": str(work / "ui-probe.png"),
    }
    (logs / "ui-verification.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2), flush=True)


if __name__ == "__main__":
    main()

"""Run native EH, source breakpoints and profiling on the installed toolchain."""

import subprocess
import sys

from build_support import ROOT
from target_catalog import PROFILING_TARGETS

PROGRAM = ROOT / "tests/explicit-frames/moving.scoop"


def check_debugger(driver, work, target, probes):
    source = probes / "program.scoop"
    binary = work / ("inspect" + driver.suffix)
    subprocess.run(
        [
            driver,
            "build",
            source,
            "--target",
            target,
            "--offline",
            "--profile",
            "debug",
            "--debug-info",
            "full",
            "--enable-gc-stress",
            "-o",
            binary,
        ],
        cwd=work,
        check=True,
    )
    offline = subprocess.check_output(
        [
            driver.with_name("scoop-lldb" + driver.suffix),
            "--batch",
            binary,
            "-o",
            f'command script import "{(probes / "offline.py").as_posix()}"',
        ],
        text=True,
        timeout=120,
    )
    if "SCOOP_FORMATTERS_OK" not in offline:
        raise ValueError(f"{target}: LLDB source names or variable layouts failed: {offline}")
    subprocess.run(
        [
            sys.executable,
            probes / "dap.py",
            "--adapter",
            driver.with_name("scoop-lldb-dap" + driver.suffix),
            "--formatter",
            driver.parent.parent / "share/scoop/debugger/scoop_lldb.py",
            "--program",
            binary,
            "--source",
            source,
            "--mode",
            "launch",
            "--source-map",
            "--log",
            work / "launch.jsonl",
        ],
        check=True,
        timeout=240,
    )


def check_native(driver, target, probes):
    work = driver.parent.parent.parent / "backend" / target
    work.mkdir(parents=True, exist_ok=True)
    options = [PROGRAM, "--offline", "--target", target]
    debug = work / ("debug" + driver.suffix)
    subprocess.run(
        [driver, "build", *options, "--profile", "debug", "-o", debug], cwd=work, check=True
    )
    if subprocess.check_output([debug], text=True).strip() != "256":
        raise ValueError(f"{target}: exception or GC root recovery failed")
    if probes:
        check_debugger(driver, work, target, probes.resolve())
    if target in PROFILING_TARGETS:
        optimized = work / ("optimized" + driver.suffix)
        profiled = subprocess.check_output(
            [driver, "pgo", "instrument", *options], cwd=work, text=True
        )
        subprocess.run([driver, "pgo", "optimize", "-o", optimized], cwd=work, check=True)
        if (
            profiled.strip() != "256"
            or subprocess.check_output([optimized], text=True).strip() != "256"
        ):
            raise ValueError(f"{target}: training or optimized program returned the wrong result")

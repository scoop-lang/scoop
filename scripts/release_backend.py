"""Run native EH, source breakpoints and profiling on the installed toolchain."""

import re
import subprocess
import sys

from build_support import ROOT
from target_catalog import PROFILING_TARGETS

PROGRAM = ROOT / "tests/explicit-frames/moving.scoop"


def check_darwin_tls(binary):
    """The dSYM must refer to the TLV descriptor, including after relocation."""
    dwarf = subprocess.check_output(
        ["xcrun", "dwarfdump", "--name", "threadCounter", str(binary) + ".dSYM"], text=True
    )
    address = re.search(r"DW_OP_const8u (0x[0-9a-fA-F]+), DW_OP_form_tls_address", dwarf)
    linkage = re.search(r'DW_AT_linkage_name\s+\("([^"]+)"\)', dwarf)
    if not address or not linkage:
        raise ValueError(f"Missing threadCounter TLS location in {binary}.dSYM: {dwarf}")
    symbols = subprocess.check_output(["xcrun", "nm", "-an", binary], text=True)
    for line in symbols.splitlines():
        fields = line.split()
        if len(fields) == 3 and fields[2] == "_" + linkage[1]:
            if int(fields[0], 16) == int(address[1], 16):
                return
            raise ValueError(f"threadCounter is at {fields[0]} but dSYM uses {address[1]}")
    raise ValueError(f"Missing threadCounter symbol {linkage[1]} in {binary}")


def rosetta_debugging(work):
    """Check the system debugserver independently of Scoop and its bundled LLDB."""
    probe = work / "rosetta"
    subprocess.run(
        ["xcrun", "clang", "-arch", "x86_64", "-g", "-x", "c", "-", "-o", probe],
        input=b"int main(void) { return 0; }\n",
        check=True,
    )
    subprocess.run([probe], check=True, timeout=30)
    try:
        session = subprocess.run(
            [
                "xcrun",
                "lldb",
                "--batch",
                probe,
                "-o",
                "settings set target.disable-aslr false",
                "-o",
                "breakpoint set --name main",
                "-o",
                "run",
            ],
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            timeout=45,
        )
    except subprocess.TimeoutExpired as error:
        print(f"System LLDB timed out launching the Rosetta C probe: {error.stdout!r}", flush=True)
        return False
    if "stop reason = breakpoint" in session.stdout:
        return True
    if "error: Cannot launch" in session.stdout or "error: process launch failed" in session.stdout:
        print(f"System LLDB cannot launch the Rosetta C probe: {session.stdout}", flush=True)
        return False
    raise ValueError(f"Unexpected LLDB response for the Rosetta C probe: {session.stdout}")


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
    if target.endswith("-apple-darwin"):
        check_darwin_tls(binary)
    if target == "x86_64-apple-darwin" and not rosetta_debugging(work):
        print("Rosetta DAP launch unavailable on this host. Checked x86_64 dSYM and LLDB offline.")
        return
    log = work / "launch.jsonl"
    command = [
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
        log,
    ]
    try:
        subprocess.run(command, check=True, timeout=240)
    except (subprocess.CalledProcessError, subprocess.TimeoutExpired):
        for path in (log, log.with_suffix(".jsonl.stderr")):
            if path.is_file():
                print(path.read_text(encoding="utf-8", errors="replace")[-3000:], file=sys.stderr)
        raise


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

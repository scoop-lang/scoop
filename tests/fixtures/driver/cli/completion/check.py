"""Exercise the installed query protocol without invoking a build or loading the LSP."""

import os
import shutil
import subprocess
import sys
from pathlib import Path

driver, compiler, linker, lsp, pm, pgo = map(Path, sys.argv[1:])
home = Path.cwd() / "shared home"
root = Path.cwd() / "system root"
commands = root / "libexec/scoop/commands"
commands.mkdir(parents=True)
shared = home / "commands"
shared.mkdir(parents=True)
os.environ.update(SCOOP_HOME=str(home), SCOOP_SYSROOT=str(root))


def invoke(tool, *args, status=0):
    result = subprocess.run(
        [tool, *args], capture_output=True, stdin=subprocess.DEVNULL, timeout=15
    )
    assert result.returncode == status, (args, result.returncode, result.stderr)
    assert not result.stderr, result.stderr
    return result.stdout.decode().splitlines()


def query(*before, prefix="", suffix="", tool=driver):
    header, *rows = invoke(
        tool, "--_complete", "v1", "p" + prefix, "s" + suffix, *("w" + w for w in before)
    )
    assert header == "v1"
    values = [row.split("\t")[0] for row in rows]
    assert len(values) == len(set(values))
    return values


for shell in ("bash", "zsh", "fish", "powershell"):
    script = "\n".join(invoke(driver, "completion", shell))
    assert "--_complete v1" in script and "@DRIVER@" not in script
    for name in ("scoopc", "scoop-link", "scoop-lsp", "scoop-pm", "scoop-pgo"):
        assert name in script

if os.name == "posix" and (bash := shutil.which("bash")):
    # Bash leaves the suffix in the buffer and splits words at '=' and ':'.
    script = "\n".join(invoke(driver, "completion", "bash"))
    check = subprocess.run(
        [bash, "--noprofile", "--norc", "-s", "--", str(driver)],
        input=script
        + r"""
COMP_WORDBREAKS=' =:'
COMP_LINE='scoop build --profile=rese'
COMP_POINT=$(( ${#COMP_LINE} - 2 ))
_scoop_complete "$1"
printf '<%s>\n' "${COMPREPLY[@]}"
COMP_LINE='scoop pm sea'
COMP_POINT=${#COMP_LINE}
_scoop_complete "$1"
printf '<%s>\n' "${COMPREPLY[@]}"
""",
        capture_output=True,
        text=True,
        timeout=15,
        check=True,
    )
    assert check.stdout == "<relea>\n<search >\n", (check.stdout, check.stderr)
    assert not check.stderr, check.stderr

assert query(prefix="bu") == ["build"]
assert query("completion", prefix="po") == ["powershell"]
assert query("build", prefix="--profile=r", suffix="se") == ["--profile=release"]
assert query("build", "--profile", prefix="d") == ["debug"]
assert query("build", "--help", prefix="--") == []
assert query("build", "--release", prefix="--rel") == []
assert "--profile" not in query("build", "--release", prefix="--")
assert query("build", "--release", prefix="--profile=r") == []
assert query("build", "--examples", prefix="--exam") == []
assert "--package" in query("check", "-p", "foo:bar", prefix="--pac")
assert query("build", prefix="--result-j") == []
assert query("test", "--list", prefix="--no") == []
assert query("run", "script.scoop", "--release", "input", prefix="--") == []
assert query("run", "--", prefix="--") == []
assert query("--sysroot", "pm", "check", prefix="--rel") == ["--release"]
assert query("--sysroot=pm", prefix="--sys") == []
assert query("check", "--target", prefix="wasm32-unknown") == ["wasm32-unknown-wasmgc"]
assert query("new", "--kind", prefix="dyn") == ["dynamic-library"]
assert query(prefix="__", tool=compiler) == []
assert query(prefix="ch", tool=compiler) == ["check"]
assert query(prefix="--link-mode=s", tool=linker) == ["--link-mode=static"]
assert query("query", prefix="hov", tool=lsp) == ["hover"]
assert query("registry", prefix="ini", tool=pm) == ["init"]
assert query("pm", "registry", prefix="ini") == ["init"]
assert query("--package-manager", str(pm), "pm", prefix="sea") == ["search"]
assert query(prefix="ins", tool=pgo) == ["instrument"]
assert query("--package-manager", str(pgo), "pm", prefix="opt") == ["optimize"]
assert invoke(driver, "--_complete", "v2", "p", "s", status=2) == []
assert invoke(driver, "--_complete", "v1", "p", "s", "bad", status=2) == []

Path("sample dir").mkdir()
Path("sample file").touch()
assert query("build", prefix="--sysroot=sample") == ["--sysroot=sample dir" + os.sep]
assert "sample file" in query("build", prefix="sample")
assert not Path("Cone.lock").exists()

project = Path("sample project")
(project / "examples/hello").mkdir(parents=True)
(project / "checks/smoke").mkdir(parents=True)
(project / "Cone.toml").write_text(
    """schema = 1
[cone]
group = "demo"
name = "tool"
version = "0.1.0"
kind = "library"
[[examples]]
path = "examples/hello"
[[test-cones]]
path = "checks/smoke"
""",
    encoding="utf-8",
)
assert query("build", str(project), "-p", prefix="demo:") == ["demo:tool"]
assert query("build", str(project), prefix="--package=demo:") == ["--package=demo:tool"]
assert query("build", str(project), "-p", "demo:tool", "-p", prefix="demo:") == []
assert query("run", str(project), "--example", prefix="he") == ["hello"]
assert query("run", str(project), "--examples", prefix="--example=he") == []
assert query("test", str(project), "--test-cone", prefix="sm") == ["smoke"]
assert query("pm", "members", str(project), "-p", prefix="demo:") == ["demo:tool"]
assert query("members", str(project), "--example", prefix="he", tool=pm) == ["hello"]
assert not (project / "Cone.lock").exists()
assert not (project / "target").exists()

shutil.copy2(pgo, commands / pgo.name)
assert query("pgo", prefix="opt") == ["optimize"]
assert query("pgo", "instrument", prefix="--rel") == []
assert query("pgo", "instrument", prefix="--profile=") == []
assert "--profile" not in query("optimize", prefix="--prof", tool=pgo)
assert query("pgo", "instrument", str(project), "-p", prefix="demo:") == ["demo:tool"]
assert query(
    "--package-manager", str(pm), "instrument", str(project), "--example", prefix="he", tool=pgo
) == ["hello"]
assert "pgo" in query(prefix="pg")

if os.name == "posix":

    def install(folder, name, script):
        path = folder / ("scoop-" + name)
        path.write_text("#!/bin/sh\n" + script, encoding="utf-8")
        path.chmod(0o755)
        return path

    install(
        commands,
        "probe",
        r"""
set -eu
test -n "$SCOOP_DRIVER"
test "$SCOOP_SYSROOT" = "$PWD/system root"
printf '%s\n' "$@" > seen
echo diagnostic >&2
printf 'v1\nhello world\tfrom child\nhello world\nwrong\n'
""",
    )
    install(shared, "probe", "exit 1")
    install(shared, "shared", r"printf 'v1\nuser\n'")
    install(shared, "build", "exit 1")
    install(shared, "bad", r"printf 'v1\npartial\n'; exit 1")
    install(shared, "old", r"printf 'old command\n'")
    install(shared, "broken", r"printf 'v1\npartial\nbad\trow\textra\n'")
    install(shared, "disabled", "exit 1").chmod(0o644)

    assert query(prefix="prob") == ["probe"]
    assert query(prefix="bu") == ["build"]
    assert query(prefix="disabled") == []
    assert not Path("seen").exists()
    assert query("probe", "", "--", "two words", "--sysroot", "pm", prefix="hel", suffix="ld") == [
        "hello world"
    ]
    assert Path("seen").read_text().splitlines() == [
        "--_complete",
        "v1",
        "phel",
        "sld",
        "w",
        "w--",
        "wtwo words",
        "w--sysroot",
        "wpm",
    ]
    assert query("shared") == ["user"]
    assert query("--sysroot", "other", "probe") == []
    for name in ("old", "bad", "broken", "missing", "../probe"):
        assert query(name) == []

sys.stdout.buffer.write(b"command and delegation checks passed\n")

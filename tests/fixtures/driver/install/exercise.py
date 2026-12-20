"""Build, install and exercise user commands and a real method-body generator."""

import json
import os
import shutil
import subprocess
import sys
import tomllib
from pathlib import Path

DRIVER, PM, SYSROOT, CACHE = sys.argv[1:]
FIXTURE = Path(__file__).parent
HOME = Path.cwd() / "user home" / ".scoop"
SUFFIX = ".exe" if os.name == "nt" else ""
ENV = {
    **os.environ,
    "SCOOP_HOME": str(HOME),
    "SCOOP_SYSROOT": SYSROOT,
    "SCOOP_CACHE_DIR": CACHE,
    "SCOOP_PACKAGE_CACHE_DIR": str(Path.cwd() / "packages"),
}


def run(*args, error=None):
    output = subprocess.run(args, env=ENV, capture_output=True, text=True)
    if error is not None:
        assert output.returncode and error in output.stderr, (args, output)
    else:
        assert output.returncode == 0, (args, output)
    return output.stdout


def scoop(*args, **options):
    return run(DRIVER, "--package-manager", PM, *args, **options)


def tools():
    shutil.copytree(FIXTURE / "tools", "tools")
    publish = ["pm", "publish", "tools", "--workspace", "--registry", "local", "--offline"]
    install = ["install", "test.tools:report", "--registry", "local", "--offline"]
    scoop("pm", "publish", "tools", error="--registry")
    scoop("pm", "publish", "tools", "--registry", "https://example.org/", error="local")
    scoop("install", "--path", "tools", "-p", "test.tools:common", error="executable")
    scoop(*publish)
    scoop(*publish, error="already exists")
    assert not (HOME / "bin").exists()
    assert not Path("tools/Cone.lock").exists()
    assert not scoop("install", "--list")
    scoop("install", "test.tools:common", "--registry", "local", error="executable")
    scoop(*install)
    assert not Path("Cone.lock").exists()
    assert not Path("target").exists()
    binary = HOME / "bin" / ("my-report" + SUFFIX)
    assert run(binary) == "first\n"
    assert scoop("report") == "first\n"
    listing = scoop("install", "--list")
    assert (
        "test.tools:report:1.0.0" in listing
        and ("sco report" if os.name == "nt" else "scoop report") in listing
        and "my-report" in listing
    )

    scoop("new", "consumer", "--group", "test.consumer", "--no-tests")
    consumer = Path("consumer")
    hits = json.loads(scoop("pm", "search", "reporting", "--registry", "local", "--json"))[
        "packages"
    ]
    assert len(hits) == 1 and hits[0]["kind"] == "library"
    key = hits[0]["coordinate"]
    package = json.loads(scoop("pm", "info", key, "--registry", "local", "--json"))["package"]
    assert package["version"] == "1.0.0"
    scoop("pm", "add", key, consumer, "--registry", "local", "--version", package["version"])
    site = consumer / "target/docs"
    scoop("doc", consumer, "--offline", "--output-dir", site)
    index = json.loads((site / "api/index.json").read_text(encoding="utf-8"))
    common = next(c for c in index["cones"] if c["coordinate"] == "test.tools:common:1.0.0")
    data = json.loads((site / common["file"]).read_text(encoding="utf-8"))
    assert any(
        item["qualifiedName"] == "test.tools.common.report"
        and item["signature"] == "public fun report(): String"
        for item in data["declarations"]
    )
    (consumer / "src/main.scoop").write_text(
        "package test.consumer\nimport test.tools.common.report\nfun main() { println(report()) }\n"
    )
    assert scoop("run", consumer, "--offline", "--release") == "first\n"
    nodes = tomllib.loads((consumer / "Cone.lock").read_text())["resolutions"][0]["nodes"]
    assert any(n["source"].get("registry") == "local" for n in nodes)
    assert scoop("run", consumer, "--frozen", "--release") == "first\n"

    manifest = consumer / "Cone.toml"
    original = manifest.read_text()
    for entry, reason in [
        ('subcommand = "report"', "already installed by test.tools:report"),
        ('subcommand = "run"', "provided by the toolchain"),
        ('bin = "../oops"', "invalid [tool.install]"),
        ('bin = "scoop-install"', "provided by the toolchain"),
        ('invalid = "oops"', "invalid [tool.install]"),
        ("", "must declare"),
    ]:
        manifest.write_text(original + "\n[tool.install]\n" + entry + "\n")
        scoop("install", "--path", consumer, "--offline", error=reason)
    assert run(binary) == "first\n"
    existing = HOME / "bin" / ("taken" + SUFFIX)
    existing.write_text("user file")
    manifest.write_text(original + '\n[tool.install]\nbin = "taken"\n')
    scoop("install", "--path", consumer, "--offline", error="refusing to overwrite")
    assert existing.read_text() == "user file"
    manifest.write_text(original)
    scoop("install", "--path", consumer, "--offline")
    assert run(HOME / "bin" / ("consumer" + SUFFIX)) == "first\n"
    scoop("uninstall", "test.consumer:consumer")

    manifest = Path("tools/report/Cone.toml")
    manifest.write_text(
        manifest.read_text()
        .replace('version = "1.0.0"', 'version = "1.1.0"', 1)
        .replace('bin = "my-report"', 'bin = "report-next"')
    )
    source = Path("tools/report/src/main.scoop")
    source.write_text('package test.tools\nfun main() { println("second") }\n')
    scoop("pm", "publish", "tools", "-p", "test.tools:report", "--registry", "local")
    scoop(*install)
    assert not binary.exists() and scoop("report") == "second\n"
    scoop("install", "test.tools:report:1.0.0", "--registry", "local", "--offline")
    assert run(binary) == "first\n"
    path = ["install", "--path", "tools", "-p", "test.tools:report", "--offline"]
    scoop(*path)
    source.write_text("package test.tools\nfun main() { missing() }\n")
    scoop(*path, error="missing")
    assert scoop("report") == "second\n"
    scoop("uninstall", "test.tools:report")
    assert not (HOME / "bin" / ("report-next" + SUFFIX)).exists()
    assert not (HOME / "commands" / ("scoop-report" + SUFFIX)).exists()
    assert not scoop("install", "--list")


def generator():
    shutil.copytree(FIXTURE / "generator", "generator")
    shutil.copyfile(FIXTURE / "generated.scoop", "generated.scoop")
    command = ["run", "generated.scoop", "--release"]
    install = ["install", "--path", "generator"]
    ENV.pop("SCOOP_HOME")
    ENV["USERPROFILE" if os.name == "nt" else "HOME"] = str(HOME.parent)
    ENV["GENERATOR_TEST_VALUE"] = "from driver"
    scoop(*command, error="no host program is registered for generator")
    scoop(*install)
    assert not (HOME / "bin" / ("value-generator" + SUFFIX)).exists()
    assert "scoop.db" in scoop("install", "--list")
    assert scoop(*command) == "42\n"
    original = Path("explicit" + SUFFIX).absolute()
    shutil.copy2(HOME / "generators" / ("scoop.db" + SUFFIX), original)
    ENV["SCOOP_HOME"] = str(HOME.relative_to(Path.cwd()))
    source = Path("generator/src/main.scoop")
    source.write_text(source.read_text().replace("return 42", "return 123"))
    scoop(*install)
    assert scoop(*command) == "123\n"
    assert scoop(*command, "--generator", f"scoop.db={original}") == "42\n"
    assert scoop(*command) == "123\n"
    declared_generator(source, original)
    scoop(*command, error="no host program is registered for generator")


def declared_generator(source, original):
    project = Path("generated-project")
    scoop("new", project, "--group", "test.consumer", "--no-tests")
    (project / "src/main.scoop").write_text(
        "package test.consumer\n" + Path("generated.scoop").read_text()
    )
    key = "test.tools:value-generator"
    scoop(
        "pm", "add", key, project, "--purpose", "build", "--path", "generator", "--version", "1.0.0"
    )
    source.write_text(source.read_text().replace("return 123", "return 456"))
    command = ["run", project, "--release"]
    assert scoop(*command, "--offline") == "456\n"
    assert scoop(*command, "--frozen", "--generator", f"scoop.db={original}") == "42\n"
    assert scoop(*command, "--frozen") == "456\n"
    assert scoop("run", "generated.scoop", "--release") == "123\n"
    scoop("uninstall", key)
    source.write_text(source.read_text().replace("return 456", "return 789"))
    assert scoop(*command, "--frozen") == "789\n"
    scoop("check", project, "--release", "--frozen")
    scoop("doc", project, "--frozen")
    scoop("pm", "publish", "generator", "--registry", "local", "--offline")
    scoop("pm", "publish", project, "--registry", "local", "--offline")
    # Exercise the default cache for a registry install with native generator inputs.
    ENV["XDG_CACHE_HOME"] = ENV["LOCALAPPDATA"] = str(HOME.parent / "cache")
    cache = ENV.pop("SCOOP_CACHE_DIR")
    scoop("install", "test.consumer:generated-project", "--registry", "local", "--offline")
    ENV["SCOOP_CACHE_DIR"] = cache
    assert any(HOME.parent.glob("**/toolchains/*"))
    assert run(HOME / "bin" / ("generated-project" + SUFFIX)) == "789\n"
    assert not (HOME / "generators" / ("scoop.db" + SUFFIX)).exists()
    assert key not in scoop("install", "--list")
    scoop("uninstall", "test.consumer:generated-project")
    scoop("pm", "remove", key, project, "--purpose", "build")
    scoop(*command, "--offline", error="no host program is registered for generator")


if __name__ == "__main__":
    tools()
    generator()
    print("user tools passed")

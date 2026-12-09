"""Stage the static registry and generate its package listing."""

import argparse
import html
import json
import shutil
from pathlib import Path
from urllib.parse import quote


def stage(public, output):
    output.mkdir(parents=True, exist_ok=False)
    shutil.copyfile(public / "config.json", output / "config.json")
    for directory in ("packages", "archives"):
        source = public / directory
        if source.is_dir():
            shutil.copytree(source, output / directory)
    rows = []
    for index in sorted((output / "packages").glob("*/*.json")):
        package = json.loads(index.read_text(encoding="utf-8"))
        key = html.escape(f"{package['group']}:{package['name']}")
        location = quote(index.relative_to(output).as_posix())
        for version in reversed(package["versions"]):
            number = html.escape(version["version"])
            targets = ", ".join(map(html.escape, version.get("supported-targets", []))) or "全部"
            status = "已撤回" if version["yanked"] else "可用"
            example = f"&quot;{key}&quot; = {{ version = &quot;={number}&quot;, registry = &quot;"
            rows.append(
                f'<tr><td><a href="{location}">{key}</a></td><td>{number}</td>'
                f"<td>{targets}</td><td>{status}</td>"
                f'<td><code>{example}<span class="base">本站地址/</span>&quot; }}</code></td></tr>'
            )
    (output / "index.html").write_text(
        '<!doctype html><html lang="zh-CN"><meta charset="utf-8">'
        '<meta name="viewport" content="width=device-width,initial-scale=1">'
        "<title>Scoop registry</title><style>body{font:1rem system-ui,sans-serif;"
        "margin:2em}table{border-collapse:collapse}th,td{text-align:left;padding:.5em;"
        "border-bottom:1px solid #ccc}code{overflow-wrap:anywhere}</style>"
        "<h1>Scoop registry</h1><table><thead><tr><th>包</th><th>版本</th><th>支持目标</th>"
        "<th>状态</th><th>依赖声明</th></tr></thead><tbody>"
        + "".join(rows)
        + "</tbody></table><script>for(const el of document.querySelectorAll('.base'))"
        "{el.textContent=new URL('.',location.href).href}</script></html>\n",
        encoding="utf-8",
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("public", type=Path)
    parser.add_argument("output", type=Path, help="New staging directory")
    args = parser.parse_args()
    stage(args.public, args.output)

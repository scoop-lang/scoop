"""Render the public package listing from the registry's per-package indexes."""

import html
from urllib.parse import quote


def render(packages):
    rows = []
    for path, package in sorted(packages, key=lambda entry: entry[0]):
        key = html.escape(f"{package['group']}:{package['name']}")
        location = quote(path)
        for version in reversed(package["versions"]):
            number = html.escape(version["version"])
            targets = ", ".join(map(html.escape, version.get("supported-targets", []))) or "全部"
            status = "已撤回" if version["yanked"] else "可用"
            example = f"&quot;{key}&quot; = {{ version = &quot;={number}&quot;, registry = &quot;"
            rows.append(
                f'<tr><td><a href="{location}">{key}</a></td><td>{number}</td>'
                f"<td>{targets}</td><td>{status}</td>"
                f'<td><code>{example}<span class="base">https://registry.scoop-lang.org/</span>&quot; }}</code></td></tr>'
            )
    return (
        '<!doctype html><html lang="zh-CN"><meta charset="utf-8">'
        '<meta name="viewport" content="width=device-width,initial-scale=1">'
        "<title>Scoop registry</title><style>body{font:1rem system-ui,sans-serif;"
        "margin:2em}table{border-collapse:collapse}th,td{text-align:left;padding:.5em;"
        "border-bottom:1px solid #ccc}code{overflow-wrap:anywhere}</style>"
        "<h1>Scoop registry</h1><table><thead><tr><th>包</th><th>版本</th><th>支持目标</th>"
        "<th>状态</th><th>依赖声明</th></tr></thead><tbody>"
        + "".join(rows)
        + "</tbody></table><script>for(const el of document.querySelectorAll('.base'))"
        "{el.textContent=new URL('.',location.href).href}</script></html>\n"
    )

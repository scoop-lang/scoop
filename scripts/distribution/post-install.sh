#!/bin/sh
# Index the installed targets' prebuilt API documentation.
set -eu

scoop_root=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
scoop_plan="$scoop_root/share/scoop/install"
scoop_targets=''
scoop_all_targets=false
scoop_error() {
    printf 'post-install: %s\n' "$*" >&2
    exit 2
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --target)
            [ "$#" -ge 2 ] && [ -n "$2" ] || scoop_error "--target requires a value"
            grep -Fxq -- "$2" "$scoop_plan/targets.list" || scoop_error "target $2 is not provided by this release"
            scoop_targets="${scoop_targets:+$scoop_targets }$2"
            shift 2 ;;
        --all-targets) scoop_all_targets=true; shift ;;
        --help|-h)
            echo 'Usage: sh post-install.sh [--target TARGET ... | --all-targets]'
            exit 0
            ;;
        *) scoop_error "unknown option: $1 (see --help)" ;;
    esac
done

scoop_version=$(head -n 1 "$scoop_root/VERSION")
scoop_installed() {
    [ -f "$scoop_root/lib/$1/scoop.core.slib" ]
}
if [ "$scoop_all_targets" = true ]; then
    [ -z "$scoop_targets" ] || scoop_error '--target and --all-targets are mutually exclusive'
    scoop_targets=''
    while IFS= read -r scoop_target; do
        if scoop_installed "$scoop_target"; then
            scoop_targets="${scoop_targets:+$scoop_targets }$scoop_target"
        else
            printf 'post-install: target %s is not installed; skipping\n' "$scoop_target" >&2
        fi
    done < "$scoop_plan/targets.list"
    [ -n "$scoop_targets" ] ||
        scoop_error "no target package is installed; extract a scoop-$scoop_version-target-<target>.tar.xz archive first"
elif [ -z "$scoop_targets" ]; then
    IFS= read -r scoop_targets < "$scoop_plan/targets.list"
fi

for scoop_target in $scoop_targets; do
    scoop_installed "$scoop_target" || scoop_error "install scoop-$scoop_version-target-$scoop_target.tar.xz first"
    [ -f "$scoop_root/docs/$scoop_target/index.html" ] || scoop_error "missing API documentation for $scoop_target"
done

{
    cat <<'HTML'
<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Scoop built-in API documentation</title></head>
<body><main><h1>Scoop built-in API documentation</h1>
<p>Select the target used to compile your application.
All pages, source text, and search resources are included locally.</p><ul>
HTML
    while IFS= read -r scoop_target; do
        if scoop_installed "$scoop_target" && [ -f "$scoop_root/docs/$scoop_target/index.html" ]; then
            printf '<li><a href="%s/index.html">%s</a></li>\n' "$scoop_target" "$scoop_target"
        fi
    done < "$scoop_plan/targets.list"
    printf '</ul></main></body></html>\n'
} > "$scoop_root/docs/index.html"
printf 'API documentation is ready in %s\n' "$scoop_root"

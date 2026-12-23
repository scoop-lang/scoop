"""Check the loader contract of each image, including private dependencies."""

import os
import re
import subprocess
import sys
from pathlib import Path

work = Path(sys.argv[1]).resolve()
libraries = {
    "libscoop_runtime.so",
    "libwidget.so",
    "libwidget_value.so",
    "libwidget_leaf.so",
    "libz.so.1",
    "libroot_value.so",
    "libroot_tail.so",
    "libroot_offset.so",
}


def check(image, expected, *paths):
    dynamic = subprocess.check_output(
        ["readelf", "-dW", work / "bin" / image], text=True, env={**os.environ, "LC_ALL": "C"}
    )
    needed = set(re.findall(r"\(NEEDED\).+?\[(.*?)\]", dynamic))
    assert needed & libraries == expected, (image, needed)
    if image == "libwidget.so":
        assert "libm.so.6" not in needed, needed
    runpaths = re.findall(r"\(RUNPATH\).+?\[(.*?)\]", dynamic)
    assert runpaths == [":".join(["$ORIGIN", *(str(work / path) for path in paths)])], (
        image,
        runpaths,
    )


# The root DSO can find the public offset in its own RUNPATH. The program
# must use its private definition and never expose that copy to the DSO.
exports = subprocess.check_output(["readelf", "--dyn-syms", "-W", work / "bin/program"], text=True)
assert "root_offset" not in exports

# The tail is outside the root DSO's RUNPATH and must be promoted.
check(
    "program",
    {"libscoop_runtime.so", "libwidget.so", "libroot_value.so", "libroot_tail.so"},
    "root-libs",
)
check("libwidget.so", {"libscoop_runtime.so", "libwidget_value.so"}, "widget-libs")
check("libscoop_runtime.so", set())

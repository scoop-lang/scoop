"""Link a C host next to the native app and run both plugin orders."""

import subprocess
import sys
from pathlib import Path

library = Path(sys.argv[1])
one, two = sys.argv[2:4]
command = sys.argv[4:]
host = library.parent / "native-host.exe"
if library.suffix == ".dll":
    imports = library.with_suffix(".lib")
    command.append(imports if imports.exists() else library.with_suffix(".dll.a"))
elif library.suffix == ".dylib":
    command.extend([library, "-Wl,-rpath,@loader_path"])
else:
    command.extend(
        [library, "-Wl,-rpath,$ORIGIN", "-Xlinker", "-rpath-link", "-Xlinker", library.parent]
    )
subprocess.run([*command, "-o", host], check=True)
for first, second in ((one, two), (two, one)):
    subprocess.run([host, first, second], check=True)

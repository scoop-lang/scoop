import sys
import tomllib
from pathlib import Path

mode, manifest_path, *inputs = sys.argv[1:]
manifest = Path(manifest_path)
base = manifest.read_text().split("[optimization]")[0]
if mode == "collect":
    manifest.write_text(base + "[optimization]\ncollect-receivers = true\n")
elif mode == "use":
    profile, dump = map(Path, inputs)
    rows = tomllib.loads(profile.read_text())["optimization"]["receivers"]
    mir = dump.read_text()
    observed = [
        row for row in rows if f"RecordReceiver {row.split()[0]}" in mir and row.split()[2] == "63"
    ]
    assert len(observed) == 1, rows
    mixed = [row for row in rows if row.split()[2] == "32"]
    assert len(mixed) == 2 and mixed[0].split()[0] == mixed[1].split()[0], rows
    entries = ", ".join(f'"{row}"' for row in [*observed, *mixed])
    manifest.write_text(f"{base}[optimization]\nreceivers = [{entries}]\n")
elif mode == "missing":
    manifest.write_text(
        base + '[optimization]\nreceivers = ["0000000000000000 0000000000000001 64"]\n'
    )
else:
    mir = Path(inputs[0]).read_text()
    assert "RecordReceiver" not in mir
    if mode == "check-fast":
        assert "ExactReceiver First" in mir and "dispatch.miss" in mir
        assert "interface Select[" in mir
        assert "weights=[63,1]" in mir
        assert "weights=[32,32]" in mir and mir.count("ExactReceiver First") == 2
        lir = Path(inputs[0]).with_name("lir.txt").read_text()
        assert any(
            "dispatch.hit" in line and "dispatch.miss" in line and "weights=[63,1]" in line
            for line in lir.splitlines()
        )
    else:
        assert mode == "check-missing" and "ExactReceiver" not in mir

"""Keep maintenance recipes driven by catalog OS, environment and architecture facts."""

import sys
import unittest
from argparse import Namespace
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import build_target
from library_sources import UI
from target_catalog import HOSTS, WASM_GC, native_target_for_host


class TargetRecipeTests(unittest.TestCase):
    def test_vendor_gui_runs_pinned_skia_recipe_with_target_prefix(self):
        work, sysroot = Path("work"), Path("sysroot")
        args = Namespace(work_dir=work, host="host", llvm_prefix=None, jobs=2, gn="gn")
        with patch("release_build.subprocess.run") as run:
            build_target.prepare(args, WASM_GC, "vendor-gui", work, sysroot)
        run.assert_called_once()
        command = run.call_args.args[0]
        self.assertEqual(command[1], UI / "scripts/build_skia.py")
        self.assertEqual(command[command.index("--target") + 1], WASM_GC)
        self.assertEqual(command[command.index("--prefix") + 1], str(sysroot / "lib" / WASM_GC))

    def test_each_host_selects_native_target_facts_without_parsing_its_triple(self):
        for host in HOSTS:
            target_name, target = native_target_for_host(host["rust_target"])
            self.assertNotEqual(target_name, "")
            self.assertEqual(target["arch"], host["arch"])


if __name__ == "__main__":
    unittest.main()

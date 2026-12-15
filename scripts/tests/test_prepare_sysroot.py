"""Select the real target-specific built-in Cone graph for builds and documentation."""

import concurrent.futures
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import prepare_sysroot
from library_sources import BASE, CORE_CONES, PLATFORM_HEADERS, SYSROOT, public_headers
from prepare_sysroot import cone_order, cone_plan, has_target_sources
from target_catalog import TARGET_FACTS

DARWIN = "aarch64-apple-darwin"
LINUX = "x86_64-unknown-linux-gnu"
WINDOWS = "x86_64-pc-windows-msvc-ucrt"


class SysrootSelectionTests(unittest.TestCase):
    def test_sdk_ships_core_and_test_with_platform_headers_from_base(self):
        self.assertEqual(CORE_CONES, ("scoop.core", "scoop.test"))
        headers = dict(public_headers(prepare_sysroot.ROOT / "runtime", SYSROOT))
        for name in PLATFORM_HEADERS:
            source = BASE / "src/scoop.platform/native" / name
            self.assertTrue(source.is_file(), source)
            self.assertEqual(headers[source], Path("scoop/platform") / name)

    def test_hmos_base_uses_its_own_os_and_complete_dependency_graph(self):
        target = "aarch64-unknown-linux-ohos"
        with tempfile.TemporaryDirectory() as temporary:
            plan = cone_plan(prepare_sysroot.ROOT / "sysroot", Path(temporary), target)
        base, gui = plan["base"], plan["gui"]
        order = plan["order"]
        self.assertEqual(
            set(base),
            {
                "scoop.core",
                "scoop.std",
                "scoop.test",
                "scoop.text.backend",
                "scoop.platform",
                "scoop.concurrent",
                "scoop.asyncio",
                "scoop.cli",
                "scoop.json",
                "scoop.markdown",
                "scoop.log",
                "scoop.log.console",
                "scoop.math",
                "scoop.regex",
                "scoop.idna",
                "scoop.charset",
                "scoop.url",
                "scoop.crypto",
                "scoop.compression",
                "scoop.http",
                "scoop.tls",
                "scoop.tls.asyncio",
                "scoop.http.asyncio",
                "scoop.http.client",
                "scoop.http.server",
                "scoop.os.nix",
                "scoop.readline",
                "scoop.terminal",
                "scoop.terminal.asyncio",
            },
        )
        self.assertEqual(
            set(gui),
            {
                "scoop.graphics",
                "scoop.graphics.svg",
                "scoop.graphics.text",
                "scoop.icons.lucide",
                "scoop.window",
                "scoop.surface",
                "scoop.window.asyncio",
                "scoop.ui",
                "scoop.ui.style",
                "scoop.ui.style.shadcn",
                "scoop.ui.style.macos",
                "scoop.ui.style.material",
                "scoop.ui.style.fluent",
                "scoop.ui.style.liquidglass",
                "scoop.ui.component",
            },
        )
        self.assertEqual(order[0], "scoop.core")
        self.assertLess(order.index("scoop.platform"), order.index("scoop.concurrent"))
        self.assertLess(order.index("scoop.concurrent"), order.index("scoop.asyncio"))
        self.assertLess(order.index("scoop.platform"), order.index("scoop.log"))
        self.assertLess(order.index("scoop.log"), order.index("scoop.log.console"))
        self.assertLess(order.index("scoop.idna"), order.index("scoop.url"))
        self.assertLess(order.index("scoop.json"), order.index("scoop.crypto"))
        self.assertLess(order.index("scoop.asyncio"), order.index("scoop.compression"))
        self.assertLess(order.index("scoop.charset"), order.index("scoop.http"))
        self.assertLess(order.index("scoop.tls"), order.index("scoop.tls.asyncio"))
        self.assertLess(order.index("scoop.http.asyncio"), order.index("scoop.http.client"))
        self.assertLess(order.index("scoop.http.asyncio"), order.index("scoop.http.server"))
        self.assertTrue(prepare_sysroot.matches_target({"os": "hmos", "env": "ohos"}, target))
        self.assertFalse(prepare_sysroot.matches_target({"os": "linux"}, target))

    def test_markdown_distribution_matches_editor_platform_dependencies(self):
        for target in [DARWIN, LINUX, WINDOWS, "aarch64-apple-ios", "aarch64-apple-ios-sim"]:
            with self.subTest(target=target), tempfile.TemporaryDirectory() as work:
                plan = cone_plan(prepare_sysroot.ROOT / "sysroot", Path(work), target)
                self.assertIn("scoop.markdown", plan["base"])
                if target in (DARWIN, LINUX, WINDOWS):
                    self.assertIn("scoop.ui.markdown", plan["gui"])
                    order = plan["order"]
                    self.assertLess(order.index("scoop.markdown"), order.index("scoop.ui.markdown"))
                else:
                    self.assertNotIn("scoop.ui.markdown", plan["gui"])

    def test_builtin_dependency_order_selects_production_target_edges(self):
        manifest = {
            "dependencies": {
                "scoop:base": "=0.1.0",
                "scoop:gui": {"when": {"os": "linux", "env": ["gnu"]}},
            },
            "test-dependencies": {"scoop:test": "=0.1.0"},
        }
        self.assertEqual(
            prepare_sysroot.target_dependencies(manifest, LINUX), ["scoop:base", "scoop:gui"]
        )
        self.assertEqual(prepare_sysroot.target_dependencies(manifest, DARWIN), ["scoop:base"])

    def test_parallel_targets_share_header_publication_and_reuse(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            runtime = root / "runtime"
            include = runtime / "include"
            include.mkdir(parents=True)
            platform = root / "source/src/scoop.platform/native"
            for name in PLATFORM_HEADERS:
                path = platform / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(f"/* {name} */\n")
            names = ("scoop_rt.h", "scoop_runtime_metadata_v1.h", "scoop_app.h")
            for name in names:
                (include / name).write_text("/* Runtime header. */\n")
            sysroot = root / "sysroot"
            with (
                patch.object(
                    prepare_sysroot.shutil, "copy2", wraps=prepare_sysroot.shutil.copy2
                ) as copy,
                concurrent.futures.ThreadPoolExecutor(max_workers=3) as pool,
            ):
                futures = [
                    pool.submit(prepare_sysroot.prepare_headers, runtime, sysroot, root / "source")
                    for _ in range(3)
                ]
                for future in futures:
                    future.result()
                self.assertEqual(copy.call_count, len(names) + len(PLATFORM_HEADERS))
            self.assertEqual(
                (sysroot / "include/scoop/platform/tty/terminal.h").read_text(),
                "/* tty/terminal.h */\n",
            )
            for name in names:
                self.assertEqual(
                    (sysroot / "include" / name).read_text(), (include / name).read_text()
                )
            (include / "scoop_rt.h").write_text("/* Updated runtime header. */\n")
            prepare_sysroot.prepare_headers(runtime, sysroot, root / "source")
            self.assertEqual(
                (sysroot / "include/scoop_rt.h").read_text(), "/* Updated runtime header. */\n"
            )

    def write_cone(self, root, name, extra=""):
        path = root / "src" / name / "Cone.toml"
        path.parent.mkdir(parents=True)
        path.write_text(f'[cone]\ngroup = "scoop"\nname = "{name}"\n' + extra)

    def test_target_graph_reuses_and_updates_selection(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            self.write_cone(root, "scoop.core")
            self.write_cone(root, "scoop.std")
            self.write_cone(
                root,
                "scoop.window",
                '[[sources]]\npath = "src"\nwhen = { os = "darwin" }\n'
                '[dependencies]\n"scoop:scoop.std" = "0.1.0"\n',
            )
            expected = ["scoop.core", "scoop.std", "scoop.window"]
            self.assertEqual(cone_order(root, root, DARWIN), expected)
            with patch("prepare_sysroot.tomllib.load", side_effect=AssertionError("cache miss")):
                self.assertEqual(cone_order(root, root, DARWIN), expected)
            self.assertEqual(cone_order(root, root, LINUX), expected[:2])
            self.assertEqual(cone_order(root, root, WINDOWS), expected[:2])
            self.write_cone(
                root, "scoop.consumer", '[dependencies]\n"scoop:scoop.window" = "0.1.0"\n'
            )
            with self.assertRaisesRegex(ValueError, "scoop:scoop.window has no source Cone"):
                cone_order(root, root, LINUX)

    def test_repository_graph_is_complete_for_every_target(self):
        with tempfile.TemporaryDirectory() as temporary:
            work = Path(temporary)
            for target in TARGET_FACTS:
                with self.subTest(target=target):
                    order = cone_order(prepare_sysroot.ROOT / "sysroot", work, target)
                    self.assertIn("scoop.core", order)

    def test_conditions_and_empty_selection_keep_compiler_responsibility(self):
        self.assertTrue(has_target_sources({}, LINUX))
        self.assertTrue(has_target_sources({"sources": []}, LINUX))
        sources = {"sources": [{"path": "src", "when": {"os": ["darwin", "linux"], "env": "none"}}]}
        self.assertTrue(has_target_sources(sources, DARWIN))
        self.assertFalse(has_target_sources(sources, LINUX))
        self.assertFalse(has_target_sources(sources, WINDOWS))
        windows = {"sources": [{"path": "src", "when": {"os": "windows", "env": "msvc-ucrt"}}]}
        self.assertTrue(has_target_sources(windows, WINDOWS))
        self.assertFalse(has_target_sources(windows, DARWIN))
        with self.assertRaisesRegex(ValueError, "unknown target predicate"):
            has_target_sources({"sources": [{"path": "src", "when": {"os": "dawr in"}}]}, DARWIN)

    def test_catalog_update_recomputes_selected_cones(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            self.write_cone(root, "scoop.core")
            self.write_cone(
                root, "scoop.machine", '[[sources]]\npath = "src"\nwhen = {arch = "x86_64"}\n'
            )
            self.assertEqual(cone_order(root, root, DARWIN), ["scoop.core"])
            changed = {**TARGET_FACTS, DARWIN: {**TARGET_FACTS[DARWIN], "arch": "x86_64"}}
            with patch("prepare_sysroot.TARGET_FACTS", changed):
                self.assertEqual(cone_order(root, root, DARWIN), ["scoop.core", "scoop.machine"])

    def test_runtime_only_does_not_select_or_build_system_cones(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            include = root / "runtime/include"
            include.mkdir(parents=True)
            for name in ("scoop_rt.h", "scoop_runtime_metadata_v1.h", "scoop_app.h"):
                (include / name).write_text("/* Runtime header. */\n")
            arguments = [
                "prepare_sysroot.py",
                "--runtime-only",
                "--target",
                DARWIN,
                "--sysroot",
                str(root / "sysroot"),
                "--runtime-root",
                str(root / "runtime"),
                "--work-dir",
                str(root / "work"),
            ]
            with (
                patch.object(sys, "argv", arguments),
                patch.object(prepare_sysroot, "runtime") as runtime,
                patch.object(
                    prepare_sysroot, "cone_plan", side_effect=AssertionError("selected Cones")
                ),
                patch.object(
                    prepare_sysroot, "build_cones", side_effect=AssertionError("built Cones")
                ),
            ):
                prepare_sysroot.main()
            self.assertEqual(runtime.call_count, 4)
            self.assertTrue((root / "sysroot/include/scoop_rt.h").is_file())
            self.assertTrue((root / "sysroot/include/scoop_app.h").is_file())

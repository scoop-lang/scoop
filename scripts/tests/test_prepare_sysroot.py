"""Select the real target-specific built-in Cone graph for builds and documentation."""

import concurrent.futures
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import prepare_sysroot
from library_sources import BASE, PLATFORM_HEADERS, SYSROOT, cone_directories, public_headers
from prepare_sysroot import cone_order, cone_plan, has_target_sources
from target_catalog import EXPLICIT_TARGETS, TARGET_FACTS

DARWIN = "aarch64-apple-darwin"
LINUX = "x86_64-unknown-linux-gnu"
WINDOWS = "x86_64-pc-windows-msvc-ucrt"


class SysrootSelectionTests(unittest.TestCase):
    def test_platform_headers_are_installed_in_the_public_include_tree(self):
        headers = dict(public_headers(prepare_sysroot.ROOT / "runtime", SYSROOT))
        for name in PLATFORM_HEADERS:
            source = BASE / "src/scoop.platform/native" / name
            self.assertTrue(source.is_file(), source)
            self.assertEqual(headers[source], Path("scoop/platform") / name)

    def test_android_selects_bionic_and_shared_posix_sources(self):
        target = "aarch64-linux-android"
        self.assertTrue(prepare_sysroot.matches_target({"os": "android", "env": "bionic"}, target))
        self.assertFalse(prepare_sysroot.matches_target({"os": ["linux", "hmos"]}, target))

    def test_hmos_source_conditions_do_not_select_linux(self):
        target = "aarch64-unknown-linux-ohos"
        self.assertTrue(prepare_sysroot.matches_target({"os": "hmos", "env": "ohos"}, target))
        self.assertFalse(prepare_sysroot.matches_target({"os": "linux"}, target))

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
            names = ("scoop_rt.h", "scoop_runtime_metadata_v1.h", "scoop_app.h", "scoop_modules.h")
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

    def test_supported_targets_filter_cones_before_source_conditions(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            self.write_cone(root, "scoop.core")
            self.write_cone(
                root,
                "scoop.window",
                f'supported-targets = ["{LINUX}", "{DARWIN}"]\n'
                '[[sources]]\npath = "src"\nwhen = { os = "linux" }\n',
            )
            self.write_cone(
                root,
                "scoop.consumer",
                f'supported-targets = ["{LINUX}"]\n'
                '[[sources]]\npath = "src"\n'
                '[dependencies]\n"scoop:scoop.window" = "0.1.0"\n',
            )
            self.assertEqual(
                cone_order(root, root, LINUX), ["scoop.core", "scoop.window", "scoop.consumer"]
            )
            self.assertEqual(cone_order(root, root, DARWIN), ["scoop.core"])
            self.assertEqual(cone_order(root, root, "x86_64-unknown-linux-musl"), ["scoop.core"])

    def test_development_workspace_uses_declared_coordinates_for_test_runtime(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            workspace, coordinates = prepare_sysroot.development_workspace(
                root, cone_directories(), ["test-runtime"], root / "lib"
            )
            manifest = tomllib.loads((workspace / "Cone.toml").read_text(encoding="utf-8"))
            self.assertEqual(coordinates["test-runtime"], "scoop.tests:runtime")
            self.assertEqual(
                manifest["overrides"]["scoop.tests:runtime"]["artifact"],
                str(root / "lib/test-runtime.slib"),
            )

    def test_repository_graph_is_complete_for_every_target(self):
        sources = {
            name: tomllib.loads((directory / "Cone.toml").read_text(encoding="utf-8"))
            for name, directory in cone_directories().items()
        }
        with tempfile.TemporaryDirectory() as temporary:
            for target, facts in TARGET_FACTS.items():
                with self.subTest(target=target):
                    plan = cone_plan(SYSROOT, Path(temporary), target)
                    if target in (
                        *EXPLICIT_TARGETS,
                        "wasm32-unknown-wasmgc",
                    ):
                        configured = ("scoop.core", "scoop.test")
                    else:
                        configured = prepare_sysroot.SYSTEM_CONES.get(facts["os"], sources)
                    selected = [
                        name for name in configured if has_target_sources(sources[name], target)
                    ]
                    self.assertCountEqual(plan["order"], selected)
                    self.assertCountEqual(plan["base"] + plan["gui"], selected)
                    built = set()
                    gui = set()
                    for name in plan["order"]:
                        manifest = sources[name]
                        cone = manifest["cone"]
                        key = f"{cone['group']}:{cone['name']}"
                        deps = set(prepare_sysroot.target_dependencies(manifest, target))
                        if key != "scoop:scoop.core":
                            deps.add("scoop:scoop.core")
                        self.assertFalse(deps - built, f"{key} built before {deps - built}")
                        if name in plan["base"]:
                            self.assertFalse(deps & gui, f"base {key} needs GUI {deps & gui}")
                        else:
                            gui.add(key)
                        built.add(key)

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

    def test_gui_groups_follow_configured_coordinates_and_refresh_the_plan(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            self.write_cone(root, "scoop.core")
            self.write_cone(root, "render")
            (root / "src/render").rename(root / "src/backend")
            self.write_cone(root, "app", '[dependencies]\n"scoop:render" = "0.1.0"\n')
            with patch("prepare_sysroot.GUI_ROOT_CONES", ["other:render"]):
                self.assertEqual(cone_plan(root, root, DARWIN)["gui"], [])
            with patch("prepare_sysroot.GUI_ROOT_CONES", ["scoop:render"]):
                plan = cone_plan(root, root, DARWIN)
                self.assertEqual(plan["base"], ["scoop.core"])
                self.assertEqual(plan["gui"], ["backend", "app"])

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
            for name in (
                "scoop_rt.h",
                "scoop_runtime_metadata_v1.h",
                "scoop_app.h",
                "scoop_modules.h",
            ):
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

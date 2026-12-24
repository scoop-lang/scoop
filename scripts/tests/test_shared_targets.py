"""Test the production plan, generated host metadata and component merge."""

import sys
import tempfile
import tomllib
import unittest
from argparse import Namespace
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import build_host
import package_component
import package_manifest
import package_toolchain
from build_external_command import COMMANDS
from build_support import RELEASE_CONFIG
from release_smoke import check_host_archive, smoke_targets
from target_catalog import (
    ANDROID_TARGET,
    ARMHF_TARGETS,
    EXPLICIT_TARGETS,
    IOS_TARGETS,
    WASI_TARGETS,
    WASM_GC,
    host_definition,
    ordered_targets,
    release_plan,
)

MAC = "aarch64-apple-darwin"
LINUX = "x86_64-unknown-linux-gnu"
WINDOWS = "x86_64-pc-windows-gnullvm"
ARM = "aarch64-unknown-linux-gnu"
HOSTS = [MAC, LINUX, WINDOWS]
MINGW = "x86_64-w64-windows-llvm-mingw-ucrt"


class SharedTargets(unittest.TestCase):
    def setUp(self):
        self.work = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.release = tomllib.loads(RELEASE_CONFIG.read_text(encoding="utf-8"))

    def fragment(self, cid, **data):
        path = self.work / f"manifest-{cid}.toml"
        package_manifest.write(
            path,
            dict(
                schema=3,
                version="1",
                release="1",
                revision="r",
                archives={cid: {"path": f"{cid}.tar.xz", "size": 1, "sha256": "a" * 64}},
                **data,
            ),
        )
        return path

    def fragments(self, hosts=HOSTS):
        plan = release_plan(hosts)
        result = []
        for h in hosts:
            entry = package_manifest.host_entry(h, self.release)
            self.assertNotIn("targets", entry)
            result.append(
                self.fragment(
                    entry["toolchain"],
                    hosts={h: entry},
                    **{"planned-targets": ordered_targets(h, plan)},
                )
            )
        for t, h in plan.items():
            result.append(
                self.fragment("target-" + t, producer=h, targets={t: {"target": "target-" + t}})
            )
        return result

    def test_every_host_gets_the_same_release_and_its_own_default(self):
        for hosts in [HOSTS, [*HOSTS, ARM]]:
            result = package_manifest.merge(self.fragments(hosts))
            self.assertEqual(set(result["targets"]), set(release_plan(hosts)))
            self.assertEqual(set(result["hosts"]), set(hosts))
            self.assertNotIn("tooling", result)
            self.assertEqual(
                set(result["archives"]),
                {
                    *(entry["toolchain"] for entry in result["hosts"].values()),
                    *(entry["target"] for entry in result["targets"].values()),
                },
            )
            for h, entry in result["hosts"].items():
                default = host_definition(h)["default_target"]
                expected = [default, *sorted(result["targets"].keys() - {default})]
                self.assertEqual(entry["default-target"], default)
                self.assertEqual(entry["targets"], expected)
                self.assertEqual(entry["ios"], list(IOS_TARGETS))
                self.assertIn(MINGW, entry["targets"])

    def test_linux_host_and_target_have_distinct_libc_requirements(self):
        for host in (LINUX, ARM):
            with self.subTest(host=host):
                entry = package_manifest.host_entry(host, self.release)
                target = self.release["targets"][entry["default-target"]]
                self.assertEqual(entry["requirements"]["minimum_libc"], "2.35")
                self.assertEqual(target["minimum_libc"], "2.31")
                for requirements in (entry["requirements"], target):
                    self.assertNotIn("minimum_gtk", requirements)
                    self.assertNotIn("minimum_libadwaita", requirements)

    def test_installer_requires_string_values_in_target_requirements(self):
        for target, requirements in self.release["targets"].items():
            for key, value in requirements.items():
                with self.subTest(target=target, key=key):
                    self.assertIsInstance(value, str)

    def test_engine_uses_one_assembly_and_no_native_sdk(self):
        self.assertEqual(release_plan(HOSTS)[WASM_GC], MAC)
        destinations = [
            str(dest.name) for _, dest in package_component.library_files(self.work, WASM_GC)
        ]
        self.assertEqual(sorted(destinations), ["host.mjs", "scoop.core.slib", "scoop.test.slib"])
        licenses = [key for key, _ in package_component.target_licenses(self.work, WASM_GC)]
        self.assertEqual(licenses, ["ryu"])

    def test_android_is_built_once_on_linux_with_a_target_sdk(self):
        plan = release_plan([*HOSTS, ARM])
        self.assertEqual(plan[ANDROID_TARGET], LINUX)
        files = [str(dst) for _, dst in package_component.library_files(self.work, ANDROID_TARGET)]
        self.assertIn(str(Path("lib") / ANDROID_TARGET / "native"), files)
        self.assertFalse(any("profiling" in name or "libunwind.a" in name for name in files))

    def test_explicit_frame_targets_do_not_package_native_unwind(self):
        plan = release_plan([*HOSTS, ARM])
        self.assertEqual(len(plan), 19)
        self.assertEqual(
            [list(plan.values()).count(h) for h in (MAC, LINUX, ARM, WINDOWS)], [6, 8, 2, 3]
        )
        self.assertEqual(
            set(ARMHF_TARGETS), {"armv7-unknown-linux-gnueabihf", "armv7-unknown-linux-musleabihf"}
        )
        self.assertEqual(set(WASI_TARGETS), {f"wasm32-wasip{i}" for i in (1, 2, 3)})
        for target in EXPLICIT_TARGETS:
            with self.subTest(target=target):
                files = package_component.library_files(self.work, target)
                self.assertNotIn("libunwind.a", [dest.name for _, dest in files])
                self.assertEqual(plan[target], LINUX)
                paths = [dest.name for _, dest in files]
                self.assertEqual("sysroot" in paths, target in WASI_TARGETS)
                self.assertEqual(paths.count("runtime.a"), 4)
                self.assertEqual(paths.count("index.cbor"), 4)
                self.assertNotIn("profile.a", paths)
                expected = ["ryu"]
                if target in WASI_TARGETS:
                    (self.work / "lib" / target / "native/wasi-libc").mkdir(parents=True)
                    expected.extend(["compiler-rt", "wasi-libc"])
                self.assertEqual(
                    [name for name, _ in package_component.target_licenses(self.work, target)],
                    expected,
                )

    def test_incomplete_or_conflicting_release_stops_before_publication(self):
        paths = self.fragments()
        with self.assertRaisesRegex(ValueError, "Duplicate.*" + MINGW):
            package_manifest.merge([*paths, self.work / f"manifest-target-{MINGW}.toml"])
        with self.assertRaisesRegex(ValueError, "Missing target.*" + MAC):
            package_manifest.merge([p for p in paths if p.name != f"manifest-target-{MAC}.toml"])
        with self.assertRaisesRegex(ValueError, "host set.*" + ARM):
            package_manifest.merge(paths, release_hosts=[*HOSTS, ARM])
        with self.assertRaisesRegex(ValueError, "Duplicate producers.*x86_64-apple-darwin"):
            release_plan([MAC, "x86_64-apple-darwin"])
        for file, key, value, error in [
            ("toolchain-" + MAC, "revision", "other", "revision"),
            ("toolchain-" + MAC, "planned-targets", [MAC], "different target list"),
            ("target-" + MINGW, "producer", LINUX, "Expected " + MINGW),
            (
                "toolchain-" + MAC,
                "hosts",
                {MAC: {"toolchain": "toolchain-" + MAC, "default-target": MINGW}},
                "default target",
            ),
            ("target-" + MINGW, "archives", {}, "Archive list"),
        ]:
            path = self.work / f"manifest-{file}.toml"
            original = path.read_text(encoding="utf-8")
            package_manifest.write(path, {**tomllib.loads(original), key: value})
            with self.subTest(key=key), self.assertRaisesRegex(ValueError, error):
                package_manifest.merge(paths, release_hosts=HOSTS)
            path.write_text(original, encoding="utf-8")

    def test_local_target_subset_and_partial_ios(self):
        paths = self.fragments()
        subset = [
            paths[0],
            self.work / f"manifest-target-{MINGW}.toml",
            self.work / f"manifest-target-{IOS_TARGETS[0]}.toml",
        ]
        host = package_manifest.merge(subset, local=True)["hosts"][MAC]
        self.assertEqual(host["default-target"], MINGW)
        self.assertEqual(host["targets"], [MINGW, IOS_TARGETS[0]])
        self.assertNotIn("ios", host)

    def test_host_installation_files_follow_the_plan(self):
        share = self.work / "share/scoop"
        share.mkdir(parents=True)
        args = Namespace(version="1", revision="r", host=WINDOWS)
        for jobs in (HOSTS, [*HOSTS, ARM]):
            args.release_host = jobs
            args.release_targets = build_host.select_targets(args, [MINGW])
            build_host.write_target_metadata(self.work, args, self.release, "3", [])
            targets = (share / "install/targets.list").read_text().splitlines()
            info = tomllib.loads((share / "toolchain.toml").read_text(encoding="utf-8"))
            self.assertEqual(targets[0], "x86_64-pc-windows-msvc-ucrt")
            self.assertNotIn("vscode_extension", info)
            self.assertNotIn("programming_skill", info)
            self.assertEqual(info["support_tag"], self.release["support_tag"])
            self.assertEqual(info["default_target"], targets[0])
            self.assertEqual(list(info["targets"]), targets)
            self.assertEqual(set(targets), set(release_plan(jobs)))

    def test_host_commands_leave_user_subcommands_available(self):
        directory = "./libexec/scoop/commands"
        for host in (MAC, LINUX, WINDOWS):
            windows = host == WINDOWS
            suffix = ".exe" if windows else ""
            files = [f"{directory}/{name}{suffix}" for name in COMMANDS]
            if windows:
                files.append(f"{directory}/libunwind.dll")
            check_host_archive(files, host, windows)
            for name in ("api", "bundle", "ios", "hmos"):
                with self.subTest(host=host, name=name), self.assertRaisesRegex(SystemExit, name):
                    check_host_archive([*files, f"{directory}/scoop-{name}{suffix}"], host, windows)

    def test_installation_does_not_schedule_foreign_programs(self):
        all_targets = list(release_plan([*HOSTS, ARM]))
        for host in [*HOSTS, ARM]:
            link, execute = smoke_targets(host, all_targets)
            self.assertIn(MINGW, link)
            self.assertIn("aarch64-unknown-linux-ohos", link)
            self.assertIn(ANDROID_TARGET, link)
            self.assertNotIn(ANDROID_TARGET, execute)
            self.assertEqual(set(IOS_TARGETS).issubset(link), host == MAC)
            self.assertEqual(MINGW in execute, host == WINDOWS)
            self.assertIn(host_definition(host)["default_target"], execute)
            self.assertEqual(LINUX in execute, host == LINUX)
            self.assertEqual(ARM in execute, host == ARM)
            self.assertNotIn("aarch64-unknown-linux-ohos", execute)
        self.assertEqual(smoke_targets(LINUX, [MINGW]), ([MINGW], set()))

    def test_repackage_prepared_and_installed_target_notices(self):
        raw = self.work / "build"
        installed = self.work / "installed"
        for component, path in (
            ("libunwind", "unwind/share/libunwind"),
            ("compiler-rt-profile", "profiling/compiler-rt"),
        ):
            for root, expected in (
                (raw, raw / "lib" / LINUX / path / "LICENSE.TXT"),
                (
                    installed,
                    installed / f"share/licenses/target-{LINUX}" / component / "LICENSE.TXT",
                ),
            ):
                expected.parent.mkdir(parents=True, exist_ok=True)
                expected.write_text(component)
                selected = dict(package_component.target_licenses(root, LINUX))
                self.assertEqual(selected[component], [expected])

    def test_prepared_cross_inputs_do_not_change_production_jobs(self):
        parser = package_toolchain.argument_parser()
        args = parser.parse_args(["--prepared-sysroot", str(self.work), "--target", MINGW])
        args.host = MAC
        self.assertEqual(package_toolchain.selected_targets(parser, args), [MINGW])
        self.assertNotIn(MINGW, release_plan([MAC]))

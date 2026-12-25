"""Check the contents of the Android ARM64 target SDK."""

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from prepare_android import stage_native_sdk


class AndroidSdkTests(unittest.TestCase):
    def test_api30_headers_stubs_and_runtime_without_host_tools(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            ndk = root / "NDK with spaces"
            sdk = ndk / "toolchains/llvm/prebuilt/linux-x86_64"
            lib = "sysroot/usr/lib/aarch64-linux-android"
            rt = "lib/clang/21/lib/linux"
            selected = [
                "sysroot/usr/include/jni.h",
                "sysroot/usr/include/aarch64-linux-android/asm/unistd.h",
                "sysroot/usr/include/linux/netfilter/xt_AUDIT.h",
                "sysroot/usr/include/linux/netfilter/xt_connmark.h",
                "sysroot/usr/include/linux/netfilter_ipv4/ipt_ttl.h",
                "sysroot/usr/include/linux/netfilter_ipv6/ip6t_hl.h",
                f"{lib}/30/libandroid.so",
                f"{lib}/30/crtbegin_so.o",
                f"{lib}/libc++_static.a",
                f"{lib}/libc++abi.a",
                f"{rt}/libclang_rt.builtins-aarch64-android.a",
                f"{rt}/aarch64/libunwind.a",
            ]
            excluded = [
                "bin/clang",
                "sysroot/usr/include/arm-linux-androideabi/asm/unistd.h",
                "sysroot/usr/include/x86_64-linux-android/asm/unistd.h",
                f"{rt}/x86_64/libunwind.a",
                f"{lib}/33/libandroid.so",
            ]
            for name in [*selected, *excluded]:
                path = sdk / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(name)
            # Reproduce Linux NDK pairs on hosts whose filesystems permit both names.
            for name in (
                "netfilter/xt_CONNMARK.h",
                "netfilter_ipv4/ipt_TTL.h",
                "netfilter_ipv6/ip6t_HL.h",
            ):
                path = sdk / "sysroot/usr/include/linux" / name
                if not path.exists():
                    path.write_text(name)
            for name in ("NOTICE", "NOTICE.toolchain"):
                (ndk / name).write_text(name)
            dest = root / "native"
            self.assertEqual(stage_native_sdk(ndk, dest), dest / "sysroot")
            self.assertEqual(
                {p.relative_to(dest).as_posix() for p in dest.rglob("*") if p.is_file()},
                {*selected, "NOTICE", "NOTICE.toolchain"},
            )
            header = Path("sysroot/usr/include/jni.h")
            (sdk / header).write_text("new public header")
            stage_native_sdk(ndk, dest)
            self.assertEqual((dest / header).read_text(), "new public header")

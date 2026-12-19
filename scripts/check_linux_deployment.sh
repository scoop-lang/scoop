#!/usr/bin/env bash
# Exercise the installed host and its prebuilt runtime on native Linux runners.
set -euo pipefail

sdk=$(cd "${1:?pass the installed toolchain directory}" && pwd)
fixtures=$(cd "$(dirname "$0")/../tests/fixtures" && pwd)
work=$(docker volume create)
trap 'docker volume rm "$work" >/dev/null' EXIT

# Extract the target development files without upgrading the deployment image.
docker run --rm -i -v "$work:/work" ubuntu:20.04 bash -eu <<'FOCAL'
cd /tmp
apt-get -q update
apt-get download libc6 libc6-dev linux-libc-dev libgcc-s1 libgcc-9-dev libstdc++6 libstdc++-9-dev
for deb in *.deb; do
    dpkg-deb -x "$deb" /work/sysroot
done
# Absolute linker inputs such as libdl.so must resolve inside the target sysroot.
find /work/sysroot -type l -lname '/*' -print0 | while IFS= read -r -d '' link; do
    ln -srf "/work/sysroot$(readlink "$link")" "$link"
done
FOCAL

docker run --rm -i -v "$work:/work" -v "$sdk:/opt/scoop:ro" \
    -v "$fixtures/driver/linux/cli-program:/cli:ro" \
    -v "$fixtures/compiler-correctness/native-cxx/values/cone:/cxx:ro" \
    ubuntu:22.04 bash -eu <<'JAMMY'
apt-get -q update
DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends build-essential
export PATH="/opt/scoop/bin:$PATH"
scoop --version
scoop-lldb --batch -o 'script import lldb, scoop_lldb; print(lldb.SBDebugger.GetVersionString())'
cd /tmp
cp -R /cli/program /cli/machine /cxx .
scoop build program --release --offline -o ./native
./native
scoop build program --release --offline --native-sysroot /work/sysroot -o /work/cli
scoop build cxx --release --offline --native-sysroot /work/sysroot -o /work/cxx
JAMMY

docker run --rm -i -v "$work:/work:ro" ubuntu:20.04 bash -eu <<'DEPLOY'
getconf GNU_LIBC_VERSION
cli=$(/work/cli)
cxx=$(/work/cxx)
test "$cli" = "$(printf 'Linux %s\nGC and EH passed' "$(uname -m)")"
test "$cxx" = cxx-finalize
echo "Ubuntu 20.04 deployment passed on $(uname -m)"
DEPLOY

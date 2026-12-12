"""Publish verified toolchain archives and installer-compatible indexes to R2."""

import argparse
import subprocess
import tempfile
import tomllib
from pathlib import Path

from package_manifest import write
from target_catalog import host_definition

IMMUTABLE_CACHE = "public, max-age=31536000, immutable"


def publish(manifest_path, bucket, endpoint_url, *, latest=False):
    manifest = tomllib.loads(manifest_path.read_text(encoding="utf-8"))
    version = manifest["version"]
    locations = {manifest["tooling"]: "shared"}
    for host, entry in manifest["hosts"].items():
        locations[entry["toolchain"]] = host_definition(host)["os"]
    for entry in manifest["targets"].values():
        locations[entry["target"]] = "targets"

    def upload(source, key, content_type, cache_control=IMMUTABLE_CACHE):
        subprocess.run(
            [
                "aws",
                "s3",
                "cp",
                str(source),
                f"s3://{bucket}/{key}",
                "--endpoint-url",
                endpoint_url,
                "--only-show-errors",
                "--no-progress",
                "--content-type",
                content_type,
                "--cache-control",
                cache_control,
            ],
            check=True,
        )
        print(f"Uploaded {key}")

    for component, archive in manifest["archives"].items():
        source = manifest_path.parent / archive["path"]
        key = f"{version}/{locations[component]}/{source.name}"
        upload(source, key, "application/octet-stream")
        archive["path"] = "../" + key

    with tempfile.TemporaryDirectory(prefix="scoop-release-") as temporary:
        work = Path(temporary)
        index_key = f"versions/{version}.toml"
        index = work / "manifest.toml"
        write(index, manifest)
        upload(index, index_key, "application/toml")
        if latest:
            pointer = work / "latest.toml"
            write(pointer, {"schema": 1, "release": manifest["release"], "manifest": index_key})
            upload(pointer, "latest.toml", "application/toml", "no-cache")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path, help="Merged and verified release manifest")
    parser.add_argument("--bucket", required=True, help="R2 bucket name")
    parser.add_argument("--endpoint-url", required=True, help="R2 S3 API endpoint")
    parser.add_argument(
        "--latest", action="store_true", help="Update the root latest.toml toolchain index"
    )
    args = parser.parse_args()
    publish(args.manifest, args.bucket, args.endpoint_url, latest=args.latest)


if __name__ == "__main__":
    main()

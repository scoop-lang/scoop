# /// script
# requires-python = ">=3.11"
# dependencies = ["boto3>=1.38,<2"]
# ///
"""Publish Scoop registry files to a Cloudflare R2 bucket."""

import argparse
import hashlib
import json
import os
import subprocess
import sys
import tempfile
from contextlib import closing
from pathlib import Path

import boto3
from botocore.config import Config
from botocore.exceptions import BotoCoreError, ClientError
from registry_catalog import CATALOG, INDEX, MARKER, catalog, encode, merge
from registry_page import render

IMMUTABLE = "public, max-age=31536000, immutable"
SEARCH_CACHE = "public, max-age=3600, stale-if-error=86400"


class Conflict(ValueError):
    """A conditional index update lost a race."""


def read_object(client, bucket, key):
    try:
        response = client.get_object(Bucket=bucket, Key=key)
    except ClientError as error:
        if error.response["Error"]["Code"] == "NoSuchKey":
            return None, None
        raise
    with closing(response["Body"]) as body:
        return body.read(), response["ETag"]


def write_index(client, bucket, key, data, etag, content_type="application/json"):
    condition = {"IfMatch": etag} if etag is not None else {"IfNoneMatch": "*"}
    try:
        client.put_object(
            Bucket=bucket,
            Key=key,
            Body=data,
            ContentType=content_type,
            CacheControl=SEARCH_CACHE if key == CATALOG else "no-cache",
            **condition,
        )
    except ClientError as error:
        if error.response["ResponseMetadata"]["HTTPStatusCode"] in (409, 412):
            raise Conflict(
                f"{key} changed during publication; retry with the current index"
            ) from error
        raise


def upload_archive(client, bucket, root, record):
    key = record["archive"]
    try:
        with (root / key).open("rb") as stream:
            client.put_object(
                Bucket=bucket,
                Key=key,
                Body=stream,
                IfNoneMatch="*",
                ContentType="application/zstd",
                CacheControl=IMMUTABLE,
            )
    except ClientError as error:
        if error.response["ResponseMetadata"]["HTTPStatusCode"] != 412:
            raise
        # A previous attempt may already have uploaded these unpublished bytes.
        response = client.get_object(Bucket=bucket, Key=key)
        digest = hashlib.sha256()
        with closing(response["Body"]) as body:
            for chunk in body.iter_chunks(1024 * 1024):
                digest.update(chunk)
        if digest.hexdigest() != record["sha256"]:
            raise ValueError(f"different archive already exists at {key}") from error


def registry(pm, root, command, *arguments):
    subprocess.run(
        [pm, "registry", command, "--root", root, *arguments],
        check=True,
        stdout=subprocess.DEVNULL,
    )


def indexes(client, bucket):
    pages = client.get_paginator("list_objects_v2").paginate(Bucket=bucket, Prefix="packages/")
    return sorted(
        obj["Key"]
        for page in pages
        for obj in page.get("Contents", [])
        if INDEX.fullmatch(obj["Key"])
    )


def write_detail(client, bucket, root, key):
    data = (root / key).read_bytes()
    try:
        client.put_object(
            Bucket=bucket,
            Key=key,
            Body=data,
            ContentType="application/json",
            CacheControl=IMMUTABLE,
            IfNoneMatch="*",
        )
    except ClientError as error:
        if error.response["ResponseMetadata"]["HTTPStatusCode"] != 412:
            raise
        existing, _ = read_object(client, bucket, key)
        if existing != data:
            raise ValueError(f"different metadata already exists at {key}") from error


def store(root, key, data):
    path = root / key
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)


def restore(client, bucket, root, key, data, known=()):
    """Stage one sparse index, loading source only for missing historical details."""
    if not INDEX.fullmatch(key) or data is None:
        raise ValueError(f"missing or invalid package index {key}")
    store(root, key, data)
    name = key.removeprefix("packages/").removesuffix(".json")
    missing = []
    for release in json.loads(data)["versions"]:
        version = release["version"]
        if any(c in version for c in "/\\:") or version in {"", ".", ".."}:
            raise ValueError(f"invalid version in {key}")
        if version in known:
            continue
        detail = f"metadata/{name}/{version}.json"
        contents, _ = read_object(client, bucket, detail)
        if contents is not None:
            store(root, detail, contents)
            continue
        archive = release["archive"]
        if archive != f"archives/{name}/{version}.tar.zst":
            raise ValueError(f"missing {detail}; provide the shared archive locally for {archive}")
        path = root / archive
        path.parent.mkdir(parents=True, exist_ok=True)
        client.download_file(bucket, archive, str(path))
        missing.append(detail)
    return missing


def rebuild(client, bucket, pm, config, old, keys):
    with tempfile.TemporaryDirectory() as work:
        root = Path(work)
        store(root, "config.json", config)
        if old is not None:
            store(root, CATALOG, old)
        missing = []
        for path, data in keys:
            missing.extend(restore(client, bucket, root, path, data))
        registry(pm, root, "reindex")
        for path in missing:
            write_detail(client, bucket, root, path)
        return (root / CATALOG).read_bytes()


def update_catalog(client, bucket, pm, config, key=None, *, force=False, staged=None):
    # Re-read in this order on every attempt, including after a concurrent yank.
    for attempt in range(5):
        old, etag = read_object(client, bucket, CATALOG)
        previous = catalog(old)
        if key is not None and previous.get("search") == 1:
            current, _ = read_object(client, bucket, key)
            if staged and staged[0] == old and staged[1] == current:
                fragment = staged[2]
            else:
                fragment = rebuild(client, bucket, pm, config, old, [(key, current)])
            result = merge(previous, catalog(fragment), key)
        else:
            inputs = ((k, read_object(client, bucket, k)[0]) for k in indexes(client, bucket))
            result = rebuild(client, bucket, pm, config, old, inputs)
        if old == result and not force:
            return
        try:
            write_index(client, bucket, CATALOG, result, etag)
            return
        except Conflict:
            if attempt == 4:
                raise


def publish_site(client, bucket):
    previous, etag = read_object(client, bucket, "index.html")
    if previous and (
        MARKER in previous or b"<title>Scoop registry</title><style>body{" not in previous
    ):
        return CATALOG
    packages = []
    for key in indexes(client, bucket):
        data, _ = read_object(client, bucket, key)
        packages.append((key, json.loads(data)))
    html = render(packages).encode("utf-8")
    if previous != html:
        write_index(client, bucket, "index.html", html, etag, "text/html; charset=utf-8")
    return "index.html"


def same_release(source, release):
    def matches(path, record):
        with path.open("rb") as stream:
            return hashlib.file_digest(stream, "sha256").hexdigest() == record["sha256"]

    return matches(source, release) and all(
        matches(source.parent / release["version"] / f"{target}.tar.zst", native)
        for target, native in release.get("native-archives", {}).items()
    )


def publish(client, bucket, pm, root, action, argument=None):
    config, config_etag = read_object(client, bucket, "config.json")
    config_path = root / "config.json"
    if config is not None:
        config_path.write_bytes(config)
    elif action != "init":
        raise ValueError("config.json is missing; initialize this registry before publishing")
    if action == "init":
        registry(pm, root, "init")
        if config is None:
            write_index(client, bucket, "config.json", config_path.read_bytes(), config_etag)
        if read_object(client, bucket, CATALOG)[0] is None:
            update_catalog(client, bucket, pm, config_path.read_bytes())
        return "config.json"

    if action in {"site", "reindex"}:
        update_catalog(client, bucket, pm, config, force=action == "reindex")
        return publish_site(client, bucket) if action == "site" else CATALOG

    if action == "add":
        archive = Path(argument).resolve(strict=True)
        if not archive.name.endswith(".tar.zst"):
            raise ValueError(
                "expected the <group>/<name>/<version>.tar.zst output of scoop pm package"
            )
        group, name, version = (
            archive.parent.parent.name,
            archive.parent.name,
            archive.name.removesuffix(".tar.zst"),
        )
    else:
        group, name, version = argument.split(":")
    key = f"packages/{group}/{name}.json"
    if (
        not INDEX.fullmatch(key)
        or not version
        or version in {".", ".."}
        or any(c in version for c in "/\\:")
    ):
        raise ValueError("expected a group:name:version coordinate")

    # Give the PM only this package's existing summaries. It takes membership
    # and mutable fields from the sparse index, even when the catalog lags.
    baseline, _ = read_object(client, bucket, CATALOG)
    document = catalog(baseline)
    known = set()
    if document.get("search") == 1:
        document["packages"] = [item for item in document["packages"] if item["path"] == key]
        store(root, CATALOG, encode(document))
        known = {v["version"] for item in document["packages"] for v in item["versions"]}
    previous, etag = read_object(client, bucket, key)
    index = root / key
    missing = []
    if previous is not None:
        if action == "add":
            existing = next(
                (v for v in json.loads(previous)["versions"] if v["version"] == version), None
            )
            if existing is not None:
                if not same_release(archive, existing):
                    raise ValueError(
                        f"different release already exists at {group}:{name}:{version}"
                    )
                # A retry after the sparse write can finish the catalog without
                # rewriting the release or resetting a concurrent withdrawal.
                update_catalog(client, bucket, pm, config, key)
                return key
        missing = restore(client, bucket, root, key, previous, known)

    if action == "add":
        registry(pm, root, "add", archive)
        if not (root / "archives" / group / name / f"{version}.tar.zst").is_file():
            raise ValueError("the package output path and the archived Cone coordinate disagree")
        data = index.read_bytes()
        release = next(v for v in json.loads(data)["versions"] if v["version"] == version)
        for record in (release, *release.get("native-archives", {}).values()):
            upload_archive(client, bucket, root, record)
        missing.append(f"metadata/{group}/{name}/{version}.json")
    else:
        registry(pm, root, action, argument)
        data = index.read_bytes()
    for path in missing:
        write_detail(client, bucket, root, path)
    if data != previous:
        write_index(client, bucket, key, data, etag)
    update_catalog(
        client, bucket, pm, config, key, staged=(baseline, data, (root / CATALOG).read_bytes())
    )
    return key


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--bucket", default=os.getenv("R2_BUCKET"), help="R2 bucket name (or R2_BUCKET)"
    )
    parser.add_argument(
        "--endpoint-url",
        default=os.getenv("R2_ENDPOINT_URL"),
        help="R2 S3 API endpoint (or R2_ENDPOINT_URL)",
    )
    parser.add_argument(
        "--scoop-pm", default=os.getenv("SCOOP_PM", "scoop-pm"), help="scoop-pm executable"
    )
    commands = parser.add_subparsers(dest="action", required=True)
    commands.add_parser("init", help="Create config.json or check the existing format")
    commands.add_parser("add", help="Publish one version").add_argument(
        "argument", type=Path, metavar="ARCHIVE"
    )
    for action in ("yank", "unyank"):
        commands.add_parser(action).add_argument("argument", metavar="group:name:version")
    commands.add_parser(
        "reindex", help="Rebuild packages.json and backfill missing version details"
    )
    commands.add_parser("site", help="Rebuild the catalog and refresh the generated registry page")
    args = parser.parse_args()
    if not args.bucket or not args.endpoint_url:
        parser.error("supply --bucket and --endpoint-url or set R2_BUCKET and R2_ENDPOINT_URL")
    client = boto3.client(
        "s3",
        endpoint_url=args.endpoint_url,
        region_name="auto",
        config=Config(
            request_checksum_calculation="when_required",
            response_checksum_validation="when_required",
        ),
    )
    with tempfile.TemporaryDirectory() as root:
        key = publish(
            client,
            args.bucket,
            args.scoop_pm,
            Path(root),
            args.action,
            getattr(args, "argument", None),
        )
        print(f"s3://{args.bucket}/{key}")


if __name__ == "__main__":
    try:
        main()
    except (
        BotoCoreError,
        ClientError,
        OSError,
        ValueError,
        subprocess.CalledProcessError,
    ) as error:
        sys.exit(str(error))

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
from registry_catalog import CATALOG, MARKER, render_catalog
from registry_page import render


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
            CacheControl="no-cache",
            **condition,
        )
    except ClientError as error:
        if error.response["ResponseMetadata"]["HTTPStatusCode"] in (409, 412):
            raise ValueError(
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
                CacheControl="public, max-age=31536000, immutable",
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


def publish_site(client, bucket):
    old, catalog_etag = read_object(client, bucket, CATALOG)
    previous, etag = read_object(client, bucket, "index.html")
    pages = client.get_paginator("list_objects_v2").paginate(Bucket=bucket, Prefix="packages/")
    keys = (obj["Key"] for page in pages for obj in page.get("Contents", []))
    if old is not None or (previous and MARKER in previous):
        # Keep the directory up to date even during a manual homepage replacement.
        catalog = render_catalog(keys, old)
        if old != catalog:
            write_index(client, bucket, CATALOG, catalog, catalog_etag)
        return CATALOG

    packages = []
    for key in keys:
        if key.endswith(".json"):
            data, _ = read_object(client, bucket, key)
            packages.append((key, json.loads(data)))
    html = render(packages).encode("utf-8")
    if previous != html:
        write_index(client, bucket, "index.html", html, etag, "text/html; charset=utf-8")
    return "index.html"


def publish(client, bucket, pm, root, action, argument=None):
    def registry(command, *arguments):
        subprocess.run(
            [pm, "registry", command, "--root", root, *arguments],
            check=True,
            stdout=subprocess.DEVNULL,
        )

    config, config_etag = read_object(client, bucket, "config.json")
    config_path = root / "config.json"
    if config is not None:
        config_path.write_bytes(config)
    elif action != "init":
        raise ValueError("config.json is missing; initialize this registry before publishing")
    if action == "init":
        registry("init")
        if config is None:
            write_index(client, bucket, "config.json", config_path.read_bytes(), config_etag)
        return "config.json"

    if action == "site":
        registry("init")
        return publish_site(client, bucket)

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
    if any(
        not part or part in {".", ".."} or any(c in part for c in "/\\:")
        for part in (group, name, version)
    ):
        raise ValueError("expected a group:name:version coordinate")

    key = f"packages/{group}/{name}.json"
    previous, etag = read_object(client, bucket, key)
    index = root / key
    if previous is not None:
        index.parent.mkdir(parents=True)
        index.write_bytes(previous)
    if action == "add":
        registry("add", archive)
        if not (root / "archives" / group / name / f"{version}.tar.zst").is_file():
            raise ValueError("the package output path and the archived Cone coordinate disagree")
        data = index.read_bytes()
        release = next(v for v in json.loads(data)["versions"] if v["version"] == version)
        for record in (release, *release.get("native-archives", {}).values()):
            upload_archive(client, bucket, root, record)
    else:
        registry(action, argument)
        data = index.read_bytes()
    if data != previous:
        write_index(client, bucket, key, data, etag)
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
    commands.add_parser("site", help="Update the browser directory or the static registry page")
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

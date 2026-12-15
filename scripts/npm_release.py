"""Pack one Nori build under both npm names and resume interrupted releases."""

import argparse
import base64
import hashlib
import json
import re
import shutil
import subprocess
import tarfile
import tempfile
import time
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PACKAGES = ("@noriagentic/cli", "nori-ai-cli")
DIST = Path("dist/npm")


def channel_order(version):
    # create_nori_release bases snapshots on the *preceding* stable version.
    match = re.fullmatch(r"(\d+)\.(\d+)\.(\d+)(?:-([a-zA-Z]+)\.(\d+))?", version)
    if not match:
        raise ValueError(f"Unexpected release version: {version}")
    major, minor, patch, label, number = match.groups()
    phase = 2 if label == "next" else 1 if label is None else 0
    return int(major), int(minor), int(patch), phase, label or "", int(number or 0)


def tarball(name, version):
    stem = name.removeprefix("@").replace("/", "-")
    return (DIST / f"{stem}-{version}.tgz").resolve()


def pack(version):
    DIST.mkdir(parents=True, exist_ok=True)
    manifest = json.loads((ROOT / "nori-cli/package.json").read_text())
    with tempfile.TemporaryDirectory() as directory:
        stage = Path(directory)
        (stage / "bin").mkdir()
        for script in ("nori.js", "platform.js"):
            shutil.copy(ROOT / "nori-cli/bin" / script, stage / "bin")
        shutil.copytree("vendor", stage / "vendor")
        shutil.copy(ROOT / "README.md", stage)
        for name in PACKAGES:
            manifest.update(name=name, version=version)
            (stage / "package.json").write_text(json.dumps(manifest, indent=2) + "\n")
            subprocess.run(
                ["npm", "pack", "--pack-destination", DIST.resolve()],
                cwd=stage,
                check=True,
            )
            check_tarball(name, version)


def check_tarball(name, version):
    path = tarball(name, version)
    with tarfile.open(path) as archive:
        manifest = json.load(archive.extractfile("package/package.json"))
    if (manifest["name"], manifest["version"]) != (name, version):
        raise RuntimeError(f"Unexpected package or version in {path.name}")
    return path


def registry(path):
    # Cached package metadata may predate the previous queued release.
    url = f"https://registry.npmjs.org/{path}?t={time.time_ns()}"
    with urllib.request.urlopen(url, timeout=30) as response:
        return json.load(response)


def current_tags(name):
    return registry(f"-/package/{name.replace('/', '%2f')}/dist-tags")


def preflight(name, version):
    path = check_tarball(name, version)
    # Both packages must exist for trusted publishing, even without latest.
    metadata = registry(name.replace("/", "%2f"))
    if metadata["name"] != name:
        raise RuntimeError(f"Unexpected registry response for {name}")
    tags = metadata["dist-tags"]
    if tags.get(f"backfill-{version}", version) != version:
        raise RuntimeError(f"{name} already uses the backfill tag for another version")
    published = version in metadata["versions"]
    if published:
        dist = metadata["versions"][version]["dist"]
        with path.open("rb") as stream:
            digest = hashlib.file_digest(stream, "sha512").digest()
        if dist["integrity"] != "sha512-" + base64.b64encode(digest).decode():
            raise RuntimeError(f"{name}@{version} differs from {path.name}")
        if not dist.get("attestations", {}).get("provenance"):
            raise RuntimeError(f"{name}@{version} lacks npm provenance")
        print(f"Verified existing {name}@{version}", flush=True)

    return published


def can_advance(tags, tag, version):
    return tag not in tags or channel_order(tags[tag]) < channel_order(version)


def publish(version):
    # Check both tarballs and immutable versions before the first write.
    existing = {name: preflight(name, version) for name in PACKAGES}
    channels = ("next",) if "-" in version else ("latest", "next")
    primary = channels[0]
    temporary = f"backfill-{version}"
    for name in PACKAGES:
        if existing[name]:
            continue
        tags = current_tags(name)
        # npm publish always assigns a tag. Backfill a missing older version
        # under its own temporary tag without downgrading a live channel.
        tag = primary if can_advance(tags, primary, version) else temporary
        if tag == temporary and temporary in tags:
            raise RuntimeError(f"Unexpected existing tag {name}@{temporary}")
        subprocess.run(
            [
                "npm",
                "publish",
                str(tarball(name, version)),
                "--access",
                "public",
                "--provenance",
                "--tag",
                tag,
            ],
            check=True,
        )

    # Recheck each tag after publishing. A retry may need only these writes.
    for name in PACKAGES:
        for tag in channels:
            if can_advance(current_tags(name), tag, version):
                subprocess.run(
                    ["npm", "dist-tag", "add", f"{name}@{version}", tag], check=True
                )
        if current_tags(name).get(temporary) == version:
            subprocess.run(["npm", "dist-tag", "rm", name, temporary], check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("pack", "publish"))
    parser.add_argument("version")
    args = parser.parse_args()
    channel_order(args.version)
    if args.action == "pack":
        pack(args.version)
    else:
        publish(args.version)

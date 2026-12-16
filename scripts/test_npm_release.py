"""Exercise real packs and installs. Only the public registry boundary is faked."""

import base64
import hashlib
import io
import json
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
from urllib.parse import unquote

ROOT = Path(__file__).resolve().parents[1]
SCOPED = "@noriagentic/cli"
LEGACY = "nori-ai-cli"
NAMES = (SCOPED, LEGACY)
STABLE = "2.3.0"
SNAPSHOT = "2.3.0-next.10"


def archive(name, version):
    stem = "noriagentic-cli" if name == SCOPED else LEGACY
    return Path(f"dist/npm/{stem}-{version}.tgz")


class ReleaseTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        directory = tempfile.TemporaryDirectory()
        cls.addClassCleanup(directory.cleanup)
        cls.addClassCleanup(os.chdir, Path.cwd())
        os.chdir(directory.name)
        for target in (
            "x86_64-unknown-linux-musl",
            "aarch64-unknown-linux-musl",
            "x86_64-apple-darwin",
            "aarch64-apple-darwin",
        ):
            binary = Path("vendor") / target / "nori/nori"
            binary.parent.mkdir(parents=True)
            binary.write_text('#!/bin/sh\necho "$NORI_NPM_PACKAGE $NORI_MANAGED_BY_NPM $1"\n')
            binary.chmod(0o755)
        for version in (STABLE, SNAPSHOT, "2.4.0-alpha.1"):
            subprocess.run(
                ["python3", ROOT / "scripts/npm_release.py", "pack", version],
                check=True,
            )

    def test_install_either_name(self):
        trees = []
        for name in NAMES:
            prefix = Path(tempfile.mkdtemp(dir=Path.cwd()))
            self.addCleanup(shutil.rmtree, prefix)
            subprocess.run(
                [
                    "npm",
                    "i",
                    "-g",
                    "--offline",
                    "--prefix",
                    prefix,
                    archive(name, STABLE).resolve(),
                ],
                check=True,
            )
            package = prefix / "lib/node_modules" / name
            manifest = json.loads((package / "package.json").read_text())
            self.assertEqual(manifest.pop("name"), name)
            self.assertEqual(manifest["version"], STABLE)
            payload = {
                p.relative_to(package): (p.read_bytes(), p.stat().st_mode)
                for p in package.rglob("*")
                if p.is_file() and p.name != "package.json"
            }
            self.assertEqual(
                payload[Path("README.md")][0], (ROOT / "README.md").read_bytes()
            )
            for binary in Path("vendor").glob("*/nori/nori"):
                self.assertEqual(
                    payload[binary], (binary.read_bytes(), binary.stat().st_mode)
                )
            trees.append((manifest, payload))
            for command in ("nori", "nori-ai-cli"):
                result = subprocess.check_output(
                    [prefix / "bin" / command, "--version"],
                    env={
                        **os.environ,
                        "NORI_NPM_PACKAGE": "unrelated-package",
                        "BUN_INSTALL": str(prefix / ".bun"),
                    },
                    text=True,
                )
                self.assertEqual(result, f"{name} 1 --version\n")
        self.assertEqual(*trees)

    def setUp(self):
        self.registry = {
            name: {"name": name, "versions": {}, "dist-tags": {}} for name in NAMES
        }
        self.writes = []
        self.fail_command = None
        self.during_publish = None

    def existing(self, name, version):
        digest = hashlib.sha512(archive(name, version).read_bytes()).digest()
        self.registry[name]["versions"][version] = {
            "dist": {
                "integrity": "sha512-" + base64.b64encode(digest).decode(),
                "attestations": {
                    "provenance": {"predicateType": "https://slsa.dev/provenance/v1"}
                },
            }
        }

    def publish(self, version):
        import npm_release

        def read(url, **kwargs):
            name = unquote(
                url.partition("?")[0].removeprefix("https://registry.npmjs.org/")
            )
            if name.startswith("-/package/"):
                name = name.removeprefix("-/package/").removesuffix("/dist-tags")
                return io.BytesIO(json.dumps(self.registry[name]["dist-tags"]).encode())
            return io.BytesIO(json.dumps(self.registry[name]).encode())

        def run(command, *, check):
            self.assertTrue(check)
            args = list(map(str, command))
            self.writes.append(args)
            if args == self.fail_command:
                raise subprocess.CalledProcessError(1, args)
            if args[1] == "publish":
                name = next(
                    n for n in NAMES if str(archive(n, version).resolve()) == args[2]
                )
                self.assertNotIn(version, self.registry[name]["versions"])
                self.existing(name, version)
                self.registry[name]["dist-tags"][args[-1]] = version
                if self.during_publish:
                    self.during_publish()
            elif args[2] == "add":
                name, target = args[3].rsplit("@", 1)
                self.assertIn(target, self.registry[name]["versions"])
                self.registry[name]["dist-tags"][args[4]] = target
            else:
                del self.registry[args[3]]["dist-tags"][args[4]]

        with patch("urllib.request.urlopen", read), patch("subprocess.run", run):
            npm_release.publish(version)

    def expected_publish(self, name, version, tag):
        return [
            "npm",
            "publish",
            str(archive(name, version).resolve()),
            "--access",
            "public",
            "--provenance",
            "--tag",
            tag,
        ]

    def test_stable_aligns_both(self):
        self.publish(STABLE)
        self.assertCountEqual(
            self.writes,
            [self.expected_publish(name, STABLE, "latest") for name in NAMES]
            + [
                ["npm", "dist-tag", "add", f"{name}@{STABLE}", "next"] for name in NAMES
            ],
        )

    def test_prereleases_only_move_next(self):
        for version, previous in (
            (SNAPSHOT, STABLE),
            (SNAPSHOT, "2.3.0-next.9"),
            ("2.4.0-alpha.1", SNAPSHOT),
        ):
            self.setUp()
            for name in NAMES:
                self.registry[name]["dist-tags"] = {"latest": STABLE, "next": previous}
            self.publish(version)
            self.assertCountEqual(
                self.writes,
                [self.expected_publish(name, version, "next") for name in NAMES],
            )

    def test_retry_either_half_and_failed_alignment(self):
        for first, missing in (NAMES, NAMES[::-1]):
            self.setUp()
            self.existing(first, STABLE)
            self.registry[first]["dist-tags"]["latest"] = STABLE
            self.publish(STABLE)
            self.assertCountEqual(
                self.writes,
                [self.expected_publish(missing, STABLE, "latest")]
                + [
                    ["npm", "dist-tag", "add", f"{name}@{STABLE}", "next"]
                    for name in NAMES
                ],
            )

    def test_stable_retry_preserves_newer_snapshot(self):
        for name in NAMES:
            self.existing(name, STABLE)
            self.registry[name]["dist-tags"] = {"latest": STABLE, "next": SNAPSHOT}
        self.publish(STABLE)
        self.assertEqual(self.writes, [])

    def test_backfill_preserves_newer_tags(self):
        for name in NAMES:
            self.registry[name]["dist-tags"] = {
                "latest": "2.4.0",
                "next": "2.4.0-next.1",
            }
        self.existing(LEGACY, STABLE)
        self.publish(STABLE)
        self.assertEqual(
            self.writes,
            [
                self.expected_publish(SCOPED, STABLE, "backfill-2.3.0"),
                ["npm", "dist-tag", "rm", SCOPED, "backfill-2.3.0"],
            ],
        )

    def test_backfill_cleanup_after_interruption(self):
        for name in NAMES:
            self.existing(name, SNAPSHOT)
            self.registry[name]["dist-tags"] = {"next": "2.3.0-next.11"}
        self.registry[LEGACY]["dist-tags"][f"backfill-{SNAPSHOT}"] = SNAPSHOT
        self.publish(SNAPSHOT)
        self.assertEqual(
            self.writes, [["npm", "dist-tag", "rm", LEGACY, f"backfill-{SNAPSHOT}"]]
        )

    def test_conflict_stops_both_packages(self):
        self.existing(LEGACY, STABLE)
        self.registry[LEGACY]["versions"][STABLE]["dist"]["integrity"] = "sha512-wrong"
        with self.assertRaises(RuntimeError):
            self.publish(STABLE)
        self.assertEqual(self.writes, [])

    def test_channel_advances_while_publishing(self):
        def advance():
            self.registry[SCOPED]["dist-tags"]["next"] = SNAPSHOT

        self.during_publish = advance
        self.publish(STABLE)
        self.assertEqual(self.registry[SCOPED]["dist-tags"]["next"], SNAPSHOT)

    def test_missing_provenance_stops_both_packages(self):
        self.existing(LEGACY, STABLE)
        del self.registry[LEGACY]["versions"][STABLE]["dist"]["attestations"]
        with self.assertRaises(RuntimeError):
            self.publish(STABLE)
        self.assertEqual(self.writes, [])

    def test_retry_after_tag_failure(self):
        self.fail_command = ["npm", "dist-tag", "add", f"{LEGACY}@{STABLE}", "next"]
        with self.assertRaises(subprocess.CalledProcessError):
            self.publish(STABLE)
        failed = self.fail_command
        self.fail_command = None
        self.writes.clear()
        self.publish(STABLE)
        self.assertEqual(self.writes, [failed])

    def test_swapped_tarball_blocks_publication(self):
        second = archive(LEGACY, STABLE)
        self.addCleanup(second.write_bytes, second.read_bytes())
        shutil.copy(archive(SCOPED, STABLE), second)
        with self.assertRaises(RuntimeError):
            self.publish(STABLE)
        self.assertEqual(self.writes, [])

    def test_unrelated_backfill_tag_is_protected(self):
        self.registry[LEGACY]["dist-tags"] = {
            "latest": "2.4.0",
            "backfill-2.3.0": "2.3.1",
        }
        with self.assertRaises(RuntimeError):
            self.publish(STABLE)
        self.assertEqual(self.writes, [])

    def test_registry_error_is_fatal(self):
        del self.registry[LEGACY]["versions"]
        with self.assertRaises((KeyError, RuntimeError)):
            self.publish(STABLE)
        self.assertEqual(self.writes, [])


if __name__ == "__main__":
    unittest.main()

import base64
import hashlib
import importlib.util
import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock


SCRIPT = Path(__file__).with_name("fork_release.py")
SPEC = importlib.util.spec_from_file_location("fork_release", SCRIPT)
assert SPEC and SPEC.loader
fork_release = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(fork_release)


class ReleaseSelectionTests(unittest.TestCase):
    def upstream(self, release_id, tag, *, draft=False, prerelease=False):
        return {
            "id": release_id,
            "tag_name": tag,
            "draft": draft,
            "prerelease": prerelease,
            "published_at": "2026-01-01T00:00:00Z",
        }

    def test_only_stable_releases_after_baseline_are_selected(self):
        upstream = [
            self.upstream(1, "v0.2.8"),
            self.upstream(2, "v0.2.9-beta.1", prerelease=True),
            self.upstream(3, "v0.3.0", draft=True),
            self.upstream(4, "v0.2.9"),
        ]
        selected = fork_release.select_release("normal", None, upstream, [], [], 1)
        self.assertEqual(selected["version"], "0.2.9")
        self.assertEqual(selected["ownTag"], "v0.2.9-windows.1")

    def test_published_version_is_not_built_twice_but_a_draft_is_resumed(self):
        upstream = [self.upstream(10, "v0.3.0")]
        published = [{"tag_name": "v0.3.0-windows.1", "draft": False, "prerelease": False}]
        self.assertIsNone(fork_release.select_release("normal", None, upstream, published, [], 1))

        draft = [{"tag_name": "v0.3.0-windows.2", "draft": True, "prerelease": False}]
        selected = fork_release.select_release("normal", None, upstream, draft, ["v0.3.0-windows.2"], 1)
        self.assertEqual(selected["ownTag"], "v0.3.0-windows.2")
        self.assertEqual(selected["existingTag"], "v0.3.0-windows.2")

    def test_manual_rebuild_always_uses_the_next_sequence(self):
        upstream = [self.upstream(10, "v0.3.0")]
        own = [{"tag_name": "v0.3.0-windows.4", "draft": False, "prerelease": False}]
        selected = fork_release.select_release("rebuild", "0.3.0", upstream, own, [], 1)
        self.assertEqual(selected["ownTag"], "v0.3.0-windows.5")
        self.assertIsNone(selected["existingTag"])

    def test_rebuild_requires_a_stable_upstream_release(self):
        upstream = [self.upstream(10, "v0.3.0", prerelease=True)]
        with self.assertRaises(fork_release.AutomationError):
            fork_release.select_release("rebuild", "0.3.0", upstream, [], [], 1)


class ManifestTests(unittest.TestCase):
    def test_manifest_hashes_the_exact_installer_bytes(self):
        with tempfile.TemporaryDirectory() as directory:
            installer = Path(directory) / "SayIt_0.3.0_x64-setup.exe"
            installer.write_bytes(b"installer")
            value = fork_release.make_manifest("0.3.0", "v0.3.0-windows.1", installer)
        self.assertEqual(value["version"], "0.3.0")
        self.assertEqual(value["asset"], installer.name)
        self.assertEqual(
            value["sha512"],
            base64.b64encode(hashlib.sha512(b"installer").digest()).decode("ascii"),
        )

    def test_manifest_rejects_wrong_names_missing_hash_and_bad_tags(self):
        with tempfile.TemporaryDirectory() as directory:
            wrong = Path(directory) / "SayIt_0.3.1_x64-setup.exe"
            wrong.write_bytes(b"x")
            with self.assertRaises(ValueError):
                fork_release.make_manifest("0.3.0", "v0.3.0-windows.1", wrong)
        with self.assertRaises(ValueError):
            fork_release.validate_manifest({"schemaVersion": 1, "version": "0.3.0"})
        with self.assertRaises(ValueError):
            fork_release.validate_manifest(
                {
                    "schemaVersion": 1,
                    "version": "0.3.0",
                    "tag": "v0.3.0-windows.0",
                    "asset": "SayIt_0.3.0_x64-setup.exe",
                    "sha512": "A" * 86 + "==",
                }
            )


class PublishedMetadataTests(unittest.TestCase):
    def test_release_notes_are_written_verbatim(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "release.json"
            title = root / "title.txt"
            body = root / "notes.md"
            source.write_text(
                '{"tag_name":"v0.3.0","name":"SayIt v0.3.0","body":"第一行\\n\\n- item"}',
                encoding="utf-8",
            )
            args = type(
                "Args",
                (),
                {
                    "input": str(source),
                    "upstream_tag": "v0.3.0",
                    "title_file": str(title),
                    "body_file": str(body),
                },
            )()
            self.assertEqual(fork_release.release_notes(args), 0)
            self.assertEqual(title.read_text(encoding="utf-8"), "SayIt v0.3.0")
            self.assertEqual(body.read_text(encoding="utf-8"), "第一行\n\n- item")

    def test_channel_uses_highest_semver_even_if_an_older_rebuild_is_newer_in_time(self):
        def release(version, sequence):
            return {
                "tag_name": f"v{version}-windows.{sequence}",
                "draft": False,
                "prerelease": False,
                "assets": [
                    {"name": "update.json", "browser_download_url": "test"},
                    {"name": f"SayIt_{version}_x64-setup.exe", "browser_download_url": "test"},
                ],
            }

        releases = [release("0.2.8", 2), release("0.3.0", 1)]
        with mock.patch.object(
            fork_release,
            "download_asset",
            side_effect=[
                b'{"schemaVersion":1,"version":"0.3.0","tag":"v0.3.0-windows.1",'
                b'"asset":"SayIt_0.3.0_x64-setup.exe","sha512":"' + b"A" * 86 + b'=="}',
            ],
        ):
            value = fork_release.channel_manifest(releases)
        self.assertEqual(value["tag"], "v0.3.0-windows.1")

    def test_channel_branch_is_created_and_then_updated_fast_forward(self):
        def release(version):
            return {
                "tag_name": f"v{version}-windows.1",
                "draft": False,
                "prerelease": False,
                "assets": [
                    {"name": "update.json", "browser_download_url": "test"},
                    {"name": f"SayIt_{version}_x64-setup.exe", "browser_download_url": "test"},
                ],
            }

        def manifest(version):
            return json.dumps(
                {
                    "schemaVersion": 1,
                    "version": version,
                    "tag": f"v{version}-windows.1",
                    "asset": f"SayIt_{version}_x64-setup.exe",
                    "sha512": "A" * 86 + "==",
                }
            ).encode()

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            origin = root / "origin.git"
            work = root / "work"
            subprocess.run(["git", "init", "--bare", str(origin)], check=True, capture_output=True)
            subprocess.run(["git", "init", str(work)], check=True, capture_output=True)
            subprocess.run(["git", "-C", str(work), "remote", "add", "origin", str(origin)], check=True)
            subprocess.run(["git", "-C", str(work), "config", "user.name", "Test"], check=True)
            subprocess.run(["git", "-C", str(work), "config", "user.email", "test@example.com"], check=True)
            previous = Path.cwd()
            os.chdir(work)
            try:
                with (
                    mock.patch.object(fork_release, "api_list", return_value=[release("0.3.0")]),
                    mock.patch.object(fork_release, "download_asset", return_value=manifest("0.3.0")),
                ):
                    self.assertEqual(fork_release.update_channel(object()), 0)
                first = subprocess.run(
                    ["git", "--git-dir", str(origin), "show", "release-channel:update.json"],
                    check=True,
                    capture_output=True,
                ).stdout
                self.assertEqual(json.loads(first)["version"], "0.3.0")

                with (
                    mock.patch.object(fork_release, "api_list", return_value=[release("0.3.1")]),
                    mock.patch.object(fork_release, "download_asset", return_value=manifest("0.3.1")),
                ):
                    self.assertEqual(fork_release.update_channel(object()), 0)
                second = subprocess.run(
                    ["git", "--git-dir", str(origin), "show", "release-channel:update.json"],
                    check=True,
                    capture_output=True,
                ).stdout
                self.assertEqual(json.loads(second)["version"], "0.3.1")
            finally:
                os.chdir(previous)


if __name__ == "__main__":
    unittest.main()

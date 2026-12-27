"""Synthetic pin, executable and scan-report tests. No network or installed Discord."""

import copy
import hashlib
import io
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import tarfile
import tempfile
import unittest

import pins


REVISION = "a" * 40


def pin(channel="stable", platform="linux", version="1.2.3", digest="a" * 64):
    return {"channel": channel, "platform": platform, "arch": "x64", "version": version, "package_sha256": digest,
            "url": pins.official_url(channel, platform, version)}


def all_pins():
    return [pin(channel, platform) for channel in pins.CHANNELS for platform in pins.PLATFORMS]


def report(target):
    return {**target, "kind": "Linux x86-64" if target["platform"] == "linux" else "Windows", "source": "official-cdn",
            "executable_sha256": "b" * 64, "checker_sha256": "c" * 64, "checker_revision": REVISION,
            "fingerprint": "synthetic", "relocation": "passed", "checks": [{"name": "fixture", "feature": "fixture only", "result": {"Ok": "found"}}]}


def elf(machine=62):
    header = bytearray(64)
    header[:7] = b"\x7fELF\x02\x01\x01"
    struct.pack_into("<H", header, 18, machine)
    return bytes(header)


def pe(machine=0x8664):
    header = bytearray(90)
    header[:2] = b"MZ"
    struct.pack_into("<I", header, 60, 64)
    header[64:68] = b"PE\0\0"
    struct.pack_into("<H", header, 68, machine)
    struct.pack_into("<H", header, 88, 0x20b)
    return bytes(header)


class PinTests(unittest.TestCase):
    def test_exact_matrix_and_round_trip(self):
        expected = all_pins()
        self.assertEqual(pins.matrix(list(reversed(expected))), expected)
        for target in expected:
            manifest = pins.pinned_manifest(expected, target["channel"], target["platform"])
            self.assertEqual(pins.from_manifest(target["channel"], target["platform"], manifest), target)

    def test_rejects_missing_duplicate_or_unofficial_pins(self):
        valid = all_pins()
        for matrix in (valid[:-1], [valid[0], *valid[:-1]]):
            with self.assertRaises(ValueError):
                pins.matrix(matrix)
        for patch in ({"arch": "arm64"}, {"url": "https://example.test/discord"}, {"version": "1.2/../../3"},
                      {"package_sha256": "b" * 63}, {"platform": "mac"}, {"url": valid[0]["url"] + "?secret=1"}):
            with self.subTest(patch=patch), self.assertRaises(ValueError):
                pins.validate_pin({**valid[0], **patch})

    def test_rejects_invalid_manifest_version(self):
        target = pin()
        for version in ([True, 2, 3], [1, 2.5, 3], [1, 2, 3, 4], [1, -2, 3], [1, 2, 2**40]):
            manifest = {"full": {"host_version": version, "package_sha256": target["package_sha256"], "url": target["url"]}}
            with self.subTest(version=version), self.assertRaises(ValueError):
                pins.from_manifest("stable", "linux", manifest)

    def test_checks_header_architecture(self):
        with tempfile.TemporaryDirectory() as folder:
            binary = Path(folder) / "fixture"
            for platform, correct, wrong in (("linux", elf(), elf(183)), ("win", pe(), pe(0xAA64))):
                binary.write_bytes(correct)
                pins.verify_image(binary, platform)
                for invalid in (wrong, b"not an executable"):
                    binary.write_bytes(invalid)
                    with self.assertRaises(ValueError):
                        pins.verify_image(binary, platform)

    def test_cache_report_matches_pin_checker_and_relocation(self):
        target = pin()
        value = report(target)
        self.assertTrue(pins.verify_report(target, value, REVISION, True))
        for patch in ({"package_sha256": "d" * 64}, {"checker_revision": "e" * 40}, {"executable_sha256": "bad"},
                      {"version": "1.2.4"}, {"relocation": "not-run"}, {"relocation": "failed"}, {"checks": []}):
            with self.subTest(patch=patch), self.assertRaises(ValueError):
                pins.verify_report(target, {**value, **patch}, REVISION, True)
        bad = copy.deepcopy(value)
        bad["checks"][0]["result"] = {"Ok": "yes", "Err": "no"}
        with self.assertRaises(ValueError):
            pins.verify_report(target, bad)
        failed = {**value, "relocation": "not-run", "checks": [{"name": "fixture", "feature": "fixture", "result": {"Err": "missing"}}]}
        self.assertFalse(pins.verify_report(target, failed, REVISION, True))


@unittest.skipUnless(all(shutil.which(command) for command in ("bash", "jq", "sha256sum", "tar", "brotli")), "local Brotli and shell tools needed")
class ScanTests(unittest.TestCase):
    def test_local_package_scan_replay_failure_and_tamper(self):
        script = Path(__file__).with_name("check.sh").resolve()
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            for channel, platform, member, payload in (("stable", "linux", "files/bin/discord-phoenix", elf()),
                                                       ("ptb", "win", "files/DiscordPTB.exe", pe())):
                with self.subTest(channel=channel, platform=platform):
                    archive, package, manifest, output = (root / name for name in ("fixture.tar", "fixture.distro", "manifest.json", "report.json"))
                    with tarfile.open(archive, "w") as tar:
                        info = tarfile.TarInfo(member)
                        info.size = len(payload)
                        tar.addfile(info, io.BytesIO(payload))
                    subprocess.run(["brotli", "-f", "-q", "0", "-o", str(package), str(archive)], check=True)
                    target = pin(channel, platform, digest=hashlib.sha256(package.read_bytes()).hexdigest())
                    manifest.write_text(json.dumps({"full": {"host_version": [1, 2, 3], "package_sha256": target["package_sha256"], "url": target["url"]}}))
                    checker = root / "checker.sh"
                    kind = "Linux x86-64" if platform == "linux" else "Windows"
                    ok = {"kind": kind, "fingerprint": "synthetic", "checks": [{"name": "fixture", "feature": "fixture", "result": {"Ok": "found"}}]}
                    fail = copy.deepcopy(ok)
                    fail["checks"][0]["result"] = {"Err": "not found"}
                    checker.write_text(f"#!/usr/bin/env bash\nif [[ \"${{FIXTURE_FAIL:-0}}\" == 1 ]]; then\n  echo '{json.dumps(fail)}'\n  exit 1\nfi\necho '{json.dumps(ok)}'\n")
                    checker.chmod(0o700)
                    env = {**os.environ, "PHOENIX_CHANNEL": channel, "PHOENIX_PLATFORM": platform, "PHOENIX_CHECKER_REVISION": REVISION,
                           "ENDCORD_VERIFY_RELOCATION": "0", "PHOENIX_REQUIRE_OFFICIAL_DOWNLOAD": "0", "FIXTURE_FAIL": "0"}
                    base = ["bash", str(script)]
                    scan = base + ["scan", str(checker), str(manifest), str(output), str(package)]
                    result = subprocess.run(scan, env=env, capture_output=True, text=True)
                    self.assertEqual(result.returncode, 0, result.stderr)
                    scanned = json.loads(output.read_text())
                    self.assertEqual(scanned["executable_sha256"], hashlib.sha256(payload).hexdigest())
                    self.assertEqual(scanned["checker_sha256"], hashlib.sha256(checker.read_bytes()).hexdigest())
                    self.assertTrue(pins.verify_report(target, scanned, REVISION))
                    self.assertEqual(scanned["source"], "provided-package")
                    with self.assertRaises(ValueError):
                        pins.verify_report(target, scanned, REVISION, require_official_download=True)
                    subprocess.run(base + ["verify", str(manifest), str(output)], env=env, check=True)
                    result = subprocess.run(scan, env={**env, "FIXTURE_FAIL": "1"}, capture_output=True, text=True)
                    self.assertEqual(result.returncode, 1, result.stderr)
                    self.assertFalse(pins.verify_report(target, json.loads(output.read_text()), REVISION))
                    package.write_bytes(b"not the pinned package")
                    result = subprocess.run(scan, env=env, capture_output=True, text=True)
                    self.assertEqual(result.returncode, 2, result.stderr)
                    self.assertIn("SHA-256 mismatch", result.stderr)


if __name__ == "__main__":
    unittest.main()

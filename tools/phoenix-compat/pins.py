"""Validate official x64 package pins, executable headers and cached scan reports."""

import argparse
import json
from pathlib import Path
import re
import struct
import sys

CHANNELS = ("stable", "ptb", "canary")
PLATFORMS = ("linux", "win")
VERSION = re.compile(r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)")
DIGEST = re.compile(r"[0-9a-f]{64}")
REVISION = re.compile(r"[0-9a-f]{40}(?:[0-9a-f]{24})?")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def valid_digest(value):
    return isinstance(value, str) and DIGEST.fullmatch(value) is not None


def official_url(channel, platform, version):
    return f"https://{channel}.dl2.discordapp.net/distro/phoenix/{channel}/{platform}/x64/{version}/full.distro"


def validate_pin(pin):
    require(isinstance(pin, dict), "pin must be an object")
    require(set(pin) == {"channel", "platform", "arch", "version", "package_sha256", "url"}, "unexpected pin fields")
    channel, platform, version = pin["channel"], pin["platform"], pin["version"]
    require(channel in CHANNELS and platform in PLATFORMS and pin["arch"] == "x64", "unsupported Phoenix target")
    require(isinstance(version, str) and VERSION.fullmatch(version), "invalid host version")
    require(all(int(part) <= 0x7fffffff for part in version.split(".")), "host version out of range")
    require(valid_digest(pin["package_sha256"]), "invalid package SHA-256")
    require(pin["url"] == official_url(channel, platform, version), "unexpected Phoenix package URL")
    return pin


def from_manifest(channel, platform, manifest):
    full = manifest["full"]
    version = full["host_version"]
    require(isinstance(version, list) and len(version) == 3 and all(type(part) is int and 0 <= part <= 0x7fffffff for part in version),
            "invalid manifest host version")
    return validate_pin({"channel": channel, "platform": platform, "arch": "x64", "version": ".".join(map(str, version)),
                         "package_sha256": full["package_sha256"], "url": full["url"]})


def matrix(pins):
    require(isinstance(pins, list) and len(pins) == len(CHANNELS) * len(PLATFORMS), "expected six platform/channel pins")
    by_target = {}
    for value in pins:
        pin = validate_pin(value)
        target = (pin["channel"], pin["platform"])
        require(target not in by_target, "duplicate platform/channel pin")
        by_target[target] = pin
    return [by_target[channel, platform] for channel in CHANNELS for platform in PLATFORMS]


def pinned_manifest(pins, channel, platform):
    pin = next(pin for pin in matrix(pins) if (pin["channel"], pin["platform"]) == (channel, platform))
    return {"full": {"host_version": list(map(int, pin["version"].split("."))), "package_sha256": pin["package_sha256"], "url": pin["url"]}}


def verify_image(path, platform):
    with open(path, "rb") as binary:
        header = binary.read(64)
        if platform == "linux":
            require(len(header) == 64 and header.startswith(b"\x7fELF\x02\x01\x01") and struct.unpack_from("<H", header, 18)[0] == 62,
                    "expected an ELF x86-64 executable")
        elif platform == "win":
            require(len(header) == 64 and header.startswith(b"MZ"), "expected a PE x86-64 executable")
            binary.seek(struct.unpack_from("<I", header, 60)[0])
            pe = binary.read(26)
            require(len(pe) == 26 and pe.startswith(b"PE\0\0") and struct.unpack_from("<H", pe, 4)[0] == 0x8664
                    and struct.unpack_from("<H", pe, 24)[0] == 0x20b, "expected a PE x86-64 executable")
        else:
            raise ValueError("unsupported Phoenix target")


def verify_report(pin, report, revision="", require_relocation=False, require_official_download=False):
    validate_pin(pin)
    require(isinstance(report, dict) and all(report.get(key) == value for key, value in pin.items()), "report does not match the package pin")
    kind = "Linux x86-64" if pin["platform"] == "linux" else "Windows"
    require(report.get("kind") == kind and report.get("source") in ("official-cdn", "provided-package"), "invalid report target")
    if require_official_download:
        require(report["source"] == "official-cdn", "report was not scanned from a CDN download")
    require(valid_digest(report.get("executable_sha256")) and valid_digest(report.get("checker_sha256")), "invalid report binary hash")
    reported_revision = report.get("checker_revision")
    require(reported_revision is None or (isinstance(reported_revision, str) and REVISION.fullmatch(reported_revision)), "invalid checker revision")
    if revision:
        require(reported_revision == revision and REVISION.fullmatch(revision), "report does not match checker revision")
    fingerprint, checks = report.get("fingerprint"), report.get("checks")
    require(isinstance(fingerprint, str) and bool(fingerprint), "missing build fingerprint")
    require(isinstance(checks, list) and bool(checks), "missing scan checks")
    for check in checks:
        require(isinstance(check, dict) and isinstance(check.get("name"), str) and check["name"] and isinstance(check.get("feature"), str),
                "invalid check entry")
        result = check.get("result")
        require(isinstance(result, dict) and set(result) in ({"Ok"}, {"Err"}) and isinstance(next(iter(result.values())), str), "invalid check result")
    relocation = report.get("relocation")
    require(relocation in ("passed", "not-run"), "relocation verification failed or missing")
    if pin["platform"] == "win":
        require(relocation == "not-run", "Linux relocation check is not applicable on Windows")
    all_passed = all("Ok" in check["result"] for check in checks)
    if pin["platform"] == "linux" and require_relocation and all_passed:
        require(relocation == "passed", "Linux relocation verification missing")
    return all_passed


def load(path):
    with open(path, encoding="utf-8-sig") as file:
        return json.load(file)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    for command in ("pin", "pinned", "verify-report"):
        sub = commands.add_parser(command)
        sub.add_argument("channel", choices=CHANNELS)
        sub.add_argument("platform", choices=PLATFORMS)
        sub.add_argument("manifest")
        if command == "verify-report":
            sub.add_argument("report")
            sub.add_argument("--revision", default="")
            sub.add_argument("--require-relocation", action="store_true")
            sub.add_argument("--require-official-download", action="store_true")
    canonical = commands.add_parser("matrix")
    canonical.add_argument("pins")
    image = commands.add_parser("verify-image")
    image.add_argument("platform", choices=PLATFORMS)
    image.add_argument("binary", type=Path)
    args = parser.parse_args()
    if args.command == "pin":
        print(json.dumps(from_manifest(args.channel, args.platform, load(args.manifest)), indent=2))
    elif args.command == "pinned":
        print(json.dumps(pinned_manifest(load(args.manifest), args.channel, args.platform), indent=2))
    elif args.command == "matrix":
        print(json.dumps(matrix(load(args.pins)), indent=2))
    elif args.command == "verify-image":
        verify_image(args.binary, args.platform)
    else:
        verify_report(from_manifest(args.channel, args.platform, load(args.manifest)), load(args.report), args.revision,
                      args.require_relocation, args.require_official_download)


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, TypeError, OSError) as error:
        sys.exit(f"Invalid Phoenix input: {error}")

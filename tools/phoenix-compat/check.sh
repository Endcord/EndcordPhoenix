#!/usr/bin/env bash
# Scan a Phoenix executable without launching it or loading Endcord into it.
set -euo pipefail
trap 'exit 2' ERR

usage() {
    echo 'Usage: check.sh manifest | check.sh scan <endcord-check> <manifest.json> <report.json> [downloaded-package] (set PHOENIX_CHANNEL and PHOENIX_PLATFORM to override canary/linux)' >&2
    exit 2
}

channel=${PHOENIX_CHANNEL:-canary}
platform=${PHOENIX_PLATFORM:-linux}
case "$channel" in stable|ptb|canary) ;; *) usage ;; esac
case "$platform" in
    linux) member=files/bin/discord-phoenix; kind='Linux x86-64' ;;
    win)
        case "$channel" in
            stable) member=files/Discord.exe ;;
            ptb) member=files/DiscordPTB.exe ;;
            canary) member=files/DiscordCanary.exe ;;
        esac
        kind='Windows'
        ;;
    *) usage ;;
esac
endpoint="https://discord.com/api/updates/distributions/phoenix/manifests/latest?channel=$channel&platform=$platform&arch=x64"

case "${1:-}" in
    manifest)
        [[ $# == 1 ]] || usage
        curl --fail --silent --show-error --retry 3 --max-time 60 \
            "$endpoint"
        exit
        ;;
    scan) [[ $# == 4 || $# == 5 ]] || usage ;;
    *) usage ;;
esac

checker=$2
manifest=$3
report=$4
[[ -x "$checker" ]] || { echo "Checker is missing: $checker" >&2; exit 2; }
version=$(jq -er '.full.host_version | select(type == "array" and length == 3 and all(.[]; type == "number" and . >= 0 and floor == .)) | join(".")' "$manifest")
digest=$(jq -er '.full.package_sha256 | select(test("^[a-f0-9]{64}$"))' "$manifest")
url=$(jq -er '.full.url' "$manifest")
expected="https://$channel.dl2.discordapp.net/distro/phoenix/$channel/$platform/x64/$version/full.distro"
[[ "$url" == "$expected" ]] || { echo 'Unexpected Phoenix package URL' >&2; exit 2; }

work=$(mktemp -d)
trap 'rm -r -- "$work"' EXIT
exe="$work/${member##*/}"
package=${5:-"$work/full.distro"}
if [[ $# == 4 ]]; then
    curl --fail --silent --show-error --retry 3 --max-time 600 --proto '=https' --output "$package" "$url"
fi
printf '%s  %s\n' "$digest" "$package" | sha256sum --check
# Windows runners use the Python Brotli package. Linux runners already have the CLI.
if [[ "$platform" == win ]] && ! command -v brotli >/dev/null; then
    python "$(dirname "$0")/decompress.py" "$package" | tar -xOf - "$member" >"$exe"
else
    brotli --decompress --stdout "$package" | tar -xOf - "$member" >"$exe"
fi

status=0
"$checker" --full --json "$exe" >"$work/check.json" || status=$?
if (( status > 1 )); then
    echo "endcord-check failed to read Phoenix (exit $status)" >&2
    exit 2
fi
mkdir -p "$(dirname "$report")"
jq -e --arg version "$version" --arg digest "$digest" --arg channel "$channel" --arg platform "$platform" --arg kind "$kind" \
    'select(.kind == $kind and (.checks | type == "array" and length > 0))
    | {channel: $channel, platform: $platform, kind: $kind, version: $version, package_sha256: $digest, source: "official-cdn", fingerprint, checks}' \
    "$work/check.json" >"$work/report.json" || exit 2
mv -- "$work/report.json" "$report"
if [[ "$platform" == linux && "$status" == 0 && "${ENDCORD_VERIFY_RELOCATION:-0}" == 1 ]]; then
    # The binary is still in the private extraction directory. Exercise both resolvers
    # without using their recorded addresses before the trap removes it.
    ENDCORD_PHOENIX_EXE="$exe" cargo test --locked --release -p endcord-loader --lib \
        relocate_menu_and_color_without_recorded_addresses -- --ignored || exit 2
fi
exit "$status"

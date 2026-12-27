#!/usr/bin/env bash
# Scan a Phoenix executable without launching it or loading Endcord into it.
set -euo pipefail
trap 'exit 2' ERR

usage() {
    echo 'Usage: check.sh manifest | pin <manifest.json> | matrix <pins.json> | pinned <pins.json> | verify <manifest.json> <report.json> | scan <endcord-check> <manifest.json> <report.json> [downloaded-package]' >&2
    echo 'Set PHOENIX_CHANNEL and PHOENIX_PLATFORM to override canary/linux.' >&2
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
script_dir=$(dirname "$0")
python=python
if ! command -v python >/dev/null; then python=python3; fi
revision=${PHOENIX_CHECKER_REVISION:-}
if [[ -n "$revision" && ! "$revision" =~ ^([a-f0-9]{40}|[a-f0-9]{64})$ ]]; then
    echo 'Invalid checker revision' >&2
    exit 2
fi
verify_report() {
    local flags=()
    if [[ "${ENDCORD_VERIFY_RELOCATION:-0}" == 1 ]]; then flags+=(--require-relocation); fi
    if [[ "${PHOENIX_REQUIRE_OFFICIAL_DOWNLOAD:-0}" == 1 ]]; then flags+=(--require-official-download); fi
    "$python" "$script_dir/pins.py" verify-report "$channel" "$platform" "$1" "$2" --revision "$revision" "${flags[@]}"
}

case "${1:-}" in
    manifest)
        [[ $# == 1 ]] || usage
        endpoint="https://discord.com/api/updates/distributions/phoenix/manifests/latest?channel=$channel&platform=$platform&arch=x64"
        curl --disable --globoff --fail --silent --show-error --retry 3 --max-time 60 --proto '=https' "$endpoint"
        exit
        ;;
    pin|pinned)
        [[ $# == 2 ]] || usage
        "$python" "$script_dir/pins.py" "$1" "$channel" "$platform" "$2"
        exit
        ;;
    matrix)
        [[ $# == 2 ]] || usage
        "$python" "$script_dir/pins.py" matrix "$2"
        exit
        ;;
    verify)
        [[ $# == 3 ]] || usage
        verify_report "$2" "$3"
        exit
        ;;
    scan) [[ $# == 4 || $# == 5 ]] || usage ;;
    *) usage ;;
esac

checker=$2
manifest=$3
report=$4
[[ -x "$checker" ]] || { echo "Checker is missing: $checker" >&2; exit 2; }
pin=$("$python" "$script_dir/pins.py" pin "$channel" "$platform" "$manifest")
digest=$(jq -er '.package_sha256' <<<"$pin")
url=$(jq -er '.url' <<<"$pin")

work=$(mktemp -d)
trap 'rm -r -- "$work"' EXIT
exe="$work/${member##*/}"
package=${5:-"$work/full.distro"}
source=provided-package
if [[ $# == 4 ]]; then
    source=official-cdn
    curl --disable --globoff --fail --silent --show-error --retry 3 --max-time 600 --proto '=https' --output "$package" "$url"
fi
sha256() {
    local hash
    hash=$(sha256sum < "$1")
    printf '%s\n' "${hash%% *}"
}
[[ "$(sha256 "$package")" == "$digest" ]] || { echo 'Phoenix package SHA-256 mismatch' >&2; exit 2; }
# Windows runners use the Python Brotli package. Linux runners already have the CLI.
if [[ "$platform" == win ]] && ! command -v brotli >/dev/null; then
    "$python" "$script_dir/decompress.py" "$package" | tar -xOf - "$member" >"$exe"
else
    brotli --decompress --stdout "$package" | tar -xOf - "$member" >"$exe"
fi
"$python" "$script_dir/pins.py" verify-image "$platform" "$exe"
executable_sha256=$(sha256 "$exe")
checker_sha256=$(sha256 "$checker")

status=0
"$checker" --full --json "$exe" >"$work/check.json" || status=$?
if (( status > 1 )); then
    echo "endcord-check failed to read Phoenix (exit $status)" >&2
    exit 2
fi
relocation=not-run
if [[ "$platform" == linux && "$status" == 0 && "${ENDCORD_VERIFY_RELOCATION:-0}" == 1 ]]; then
    # Exercise both resolvers without recorded addresses before the private extracted binary is removed.
    if ENDCORD_PHOENIX_EXE="$exe" cargo test --locked --release -p endcord-loader --lib \
        relocate_menu_and_color_without_recorded_addresses -- --ignored; then
        relocation=passed
    else
        relocation=failed
    fi
fi
mkdir -p "$(dirname "$report")"
jq -e --argjson pin "$pin" --arg kind "$kind" --arg executable_sha256 "$executable_sha256" --arg checker_sha256 "$checker_sha256" \
    --arg revision "$revision" --arg relocation "$relocation" --arg source "$source" \
    'select(.kind == $kind) | $pin + {kind: $kind, source: $source, executable_sha256: $executable_sha256,
     checker_sha256: $checker_sha256, checker_revision: (if $revision == "" then null else $revision end), relocation: $relocation, fingerprint, checks}' \
    "$work/check.json" >"$work/report.json"
mv -- "$work/report.json" "$report"
verify_report "$manifest" "$report"
expected_status=1
if jq -e 'all(.checks[]; .result | has("Ok"))' "$report" >/dev/null; then expected_status=0; fi
[[ "$status" == "$expected_status" ]] || { echo 'Checker exit status disagrees with its report' >&2; exit 2; }
exit "$status"

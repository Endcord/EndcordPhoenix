#!/usr/bin/env bash
# Report Stable and PTB compatibility for the checker from the packaged release.
set -euo pipefail

checker=${1:?pass the packaged endcord-check executable}
runner_platform=${2:?pass linux or win}
# Only CI guarantees that this packaged checker was built from the current checkout.
if [[ "${GITHUB_ACTIONS:-}" == true && -z "${PHOENIX_CHECKER_REVISION:-}" ]]; then
    export PHOENIX_CHECKER_REVISION=$(git rev-parse HEAD)
fi
export PHOENIX_REQUIRE_OFFICIAL_DOWNLOAD=1
script_dir=$(dirname "$0")
failed=0
for channel in stable ptb; do
    export PHOENIX_CHANNEL=$channel PHOENIX_PLATFORM=$runner_platform
    manifest="phoenix-$runner_platform-$channel-manifest.json"
    report="phoenix-$runner_platform-$channel.json"
    if ! bash "$script_dir/check.sh" manifest > "$manifest"; then
        echo "Could not fetch the Discord Phoenix $channel manifest on $runner_platform" >&2
        failed=1
        continue
    fi
    status=0
    bash "$script_dir/check.sh" scan "$checker" "$manifest" "$report" || status=$?
    if (( status > 1 )); then
        echo "Could not scan Discord Phoenix $channel on $runner_platform" >&2
        failed=1
        continue
    fi
    jq -r -f "$script_dir/summary.jq" "$report" | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
    if (( status == 1 )); then failed=1; fi
done
exit "$failed"

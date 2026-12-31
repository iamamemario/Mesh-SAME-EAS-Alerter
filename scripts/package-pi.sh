#!/usr/bin/env bash
# Inputs are a Linux Cargo release directory, a new output folder and the speech models to include.
set -euo pipefail
cd "$(dirname "$0")/.."
bin=${1:?provide the release directory}
out=${2:?provide an unused output directory}
case ${3:-both} in
    off) sizes=() ;;
    both) sizes=(small medium) ;;
    small|medium) sizes=("$3") ;;
    *) echo "Choose off, small, medium or both" >&2; exit 2 ;;
esac
wx=target/WXWhisper
models=$wx/models
if (( ${#sizes[@]} )); then
    [[ $(git -C "$wx" rev-parse HEAD) == "$(cat speech/WXWHISPER_REV)" ]] || { echo "Run speech/setup both cpu first" >&2; exit 1; }
fi
mkdir "$out"
cp "$bin/Meshtastic-SAME-EAS-Alerter" etc/systemd/same-* etc/pi/{setup,README.md} LICENSE "$out/"
# Anyone who receives this bundle must be able to get the source it was built from.
commit=$(git rev-parse HEAD 2>/dev/null || echo unknown)
if [[ -n $(git status --porcelain --untracked-files=no 2>/dev/null) ]]; then commit+=" with local changes, which must be provided too"; fi
cat >"$out/SOURCE.txt" <<TEXT
Mesh-SAME-EAS-Alerter, a modified version of Meshtastic-SAME-EAS-Alerter.
Released under the GNU General Public License, version 3, with no warranty. See LICENSE.

Source: https://github.com/iamamemario/Mesh-SAME-EAS-Alerter
Commit: $commit
TEXT
if (( ${#sizes[@]} )); then
    cp "$bin/wxwhisper" speech/pi_bench.py speech/live_bench.py "$out/"
    mkdir -p "$out"/{licenses,models}
    cp "$wx"/rust/src/{Whisper.txt,Jellyfish-LICENSE} "$out/licenses/"
    cp "$wx"/licenses/NOTICE.md speech/WXWHISPER_REV "$out/licenses/"
    cp "$models/places.json.gz" "$out/models/"
    for size in "${sizes[@]}"; do
        mkdir "$out/models/$size"
        cp "$models/$size"/{config.json,weights.npz,weather.safetensors,status.safetensors} "$out/models/$size/"
    done
fi
cd "$out"
chmod +x setup same-receiver Meshtastic-SAME-EAS-Alerter
hash_files() {
    if command -v sha256sum >/dev/null; then sha256sum "$@"; else shasum -a 256 "$@"; fi
}
if (( ${#sizes[@]} )); then
    chmod +x pi_bench.py live_bench.py wxwhisper
    hash_files models/places.json.gz models/*/* >models.sha256
    hash_files Meshtastic-SAME-EAS-Alerter wxwhisper setup same-* LICENSE SOURCE.txt pi_bench.py live_bench.py models.sha256 licenses/* >SHA256SUMS
else
    hash_files Meshtastic-SAME-EAS-Alerter setup same-* LICENSE SOURCE.txt >SHA256SUMS
fi

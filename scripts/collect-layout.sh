#!/bin/bash
# Collect the I-cache layout (game/pgo/hl-psx.layout) from scripted maps.
#
#   HLPSX_FRONTEND=/path/to/frontend scripts/collect-layout.sh MAP...
#
# `cargo hl-build pgo --polls` can only count the gameplay window of one input
# tape, and a layout from one route made c1a2b 14% slower. This counts every
# instruction word over polls 2400..3400 of each given play-order map (entered
# through the menu by scripts/mapnav.sh, the same maps `pgo --script` profiles) and
# binds all of them to the link map in one layout, so no map is favoured.
#
# For a separate trial set HLPSX_LAYOUT_OUT to a new absolute filename.
# Steps: `HLPSX_NO_LAYOUT=1 cargo hl-build pack --without-intro` (a link
# without a layout, and a disc that boots straight to the title menu the map navigation
# expects). Run this, review the new layout and put it at game/pgo/hl-psx.layout.
# Run `cargo hl-build pack` again. The build places the
# functions with the layout and links twice. A layout that no longer binds to
# the code fails the build (the SDK's `place` names the unbound functions
# and gates at 98% bound with no single function over 1% of the profile left out),
# so collect it again after any code change and after every `pgo` run (the profile
# moves the code).
#
# 2026-10-16 (maps 0 6 11 12 18 20 23 56 60 88 94): with this layout every one of
# the 11 maps runs at least as fast as the build before the 64-bit clean-up
# (shipped disc, polls 2400..3400), where the profile alone left three slower
# by up to 2% on I-cache placement luck.
set -eu
repo=$(cd "$(dirname "$0")/.." && pwd)
frontend=${HLPSX_FRONTEND:?set HLPSX_FRONTEND to the retained emulator frontend}
disc="$repo/dist/hl-psx.cue"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
[ $# -gt 0 ] || { echo "usage: collect-layout.sh MAP[:from:to:name]..." >&2; exit 2; }
out=${HLPSX_LAYOUT_OUT:-"$repo/game/pgo/hl-psx.layout"}
[[ $out = /* && ! -e $out ]] || { echo "set HLPSX_LAYOUT_OUT to a new absolute path" >&2; exit 2; }
jobs=${LAYOUT_JOBS:-4}
[[ $jobs =~ ^[1-9][0-9]*$ ]] || { echo "invalid LAYOUT_JOBS" >&2; exit 2; }

# Menu indices are positions in PLAY_ORDER. File order disagrees at 11 and
# 88 among the standard training windows. Check the loaded room as well.
rustc -O --edition=2021 "$repo/scripts/layout-window.rs" -o "$work/windows"
"$work/windows" > "$work/order"
link="$repo/.hlpsx/hl-psx.map"
arena=$(awk '$5=="hl_psx::WORLD_ARENA" {print $1; exit}' "$link")
host=$(awk '$5==".overlay.host" {print $1; exit}' "$link")
[[ $arena =~ ^[0-9a-fA-F]+$ ]] || { echo "no WORLD_ARENA in $link" >&2; exit 1; }

count() {
    local p=$1 from=$2 to=$3 name=$4 pulses watch start index map offset expected ids=""
    pulses=$("$repo/scripts/mapnav.sh" "$p")
    local launch=("$frontend" launch --path "$disc" --embedded-playtest --steps 40000000000
        --pad-pulses "$pulses" --no-memcard)
    # A tram ride crosses rooms without another menu selection. Watch each
    # header at its own kit offset and bind the combined overlay manifest.
    while read -r index map offset expected; do
        if [[ $host != "$arena" ]]; then offset=4; fi
        watch=$(printf '0x%x' "$((16#$arena + offset))")
        if [[ $ids != *"${watch}="* ]]; then launch+=(--route-watch-u32 "$watch"); fi
        ids="$ids $watch=$expected"
    done < <(awk -v n="$p" '$1==n || (n==0 && $1<=2)' "$work/order")
    "${launch[@]}" --stop-at-poll "$((from+30))" --route-log "$work/loc$name.csv" >/dev/null
    start=$(awk -F, -v from="$from" -v ids="$ids" -f "$repo/scripts/layout-check.awk" "$work/loc$name.csv")
    [[ -n $start ]] || { echo "window $name never reached its target at poll $from" >&2; return 1; }
    "${launch[@]}" --stop-at-poll "$to" --route-log "$work/run$name.csv" \
        --pc-log-words --pc-line-log "$work/words$name.csv" --pc-line-start-route-tick "$start" >/dev/null
    awk -F, -v start="$start" -v to="$to" -v ids="$ids" -f "$repo/scripts/layout-check.awk" "$work/run$name.csv" ||
        { echo "window $name left its room or ended early" >&2; return 1; }
}

words=()
pids=()
for spec in "$@"; do
    IFS=: read -r p from to name <<<"$spec"
    from=${from:-2400}; to=${to:-3400}; name=${name:-$p}
    [[ $p =~ ^[0-9]+$ && $from =~ ^[0-9]+$ && $to =~ ^[0-9]+$ && $name =~ ^[[:alnum:]_.-]+$ ]] &&
        (( from < to )) || { echo "invalid window $spec" >&2; exit 2; }
    row=$(awk -v n="$p" '$1==n {print; exit}' "$work/order")
    [[ -n $row ]] || { echo "unknown map $p" >&2; exit 2; }
    read -r index map offset expected <<<"$row"
    if [[ $index == 0 ]]; then map=tram; fi
    mkdir "$work/id-$name" || { echo "duplicate window $name" >&2; exit 2; }
    words+=(--window "$map" "$work/words$name.csv")
    printf '%s\n' "$index $from $to $name" >>"$work/jobs"
done
while read -r index from to name; do
    count "$index" "$from" "$to" "$name" </dev/null &
    pids+=("$!")
    while [ "$(jobs -r | wc -l)" -ge "$jobs" ]; do sleep 1; done
done <"$work/jobs"
failed=0
for pid in "${pids[@]}"; do wait "$pid" || failed=1; done
(( failed == 0 )) || { echo "collection failed, no layout written" >&2; exit 1; }
cd "$repo/.psoxide"
cargo run --release -q -p psoxide-pgo -- layout "$link" \
    "$repo/game/target/mipsel-sony-psx/release/hl-psx.exe" "${words[@]}" \
    --overlays "$repo/.hlpsx/hl-psx.overlays" "$out"
echo "layout -> $out"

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
# Steps: delete game/pgo/hl-psx.layout, `cargo hl-build pack --without-intro` (a link
# without a layout, and a disc that boots straight to the title menu the map navigation
# expects; the game executable is the same with or without the intro), run this, then
# `cargo hl-build pack` again: the build places the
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
[ -f "$repo/game/pgo/hl-psx.layout" ] && { echo "remove game/pgo/hl-psx.layout and pack first" >&2; exit 2; }

count() {
    p=$1; from=${2:-2400}; to=${3:-3400}; name=${4:-$1}
    pulses=$("$repo/scripts/mapnav.sh" "$p")
    "$frontend" launch --path "$disc" --embedded-playtest --steps 40000000000 \
        --pad-pulses "$pulses" --no-memcard --stop-at-poll $((from+30)) --route-log "$work/loc$name.csv" >/dev/null 2>&1
    start=$(awk -F, 'NR==1{for(i=1;i<=NF;i++){if($i=="route_tick")a=i;if($i=="port1_polls")b=i}} NR>1 && $b>='$from' {print $a; exit}' "$work/loc$name.csv")
    "$frontend" launch --path "$disc" --embedded-playtest --steps 40000000000 \
        --pad-pulses "$pulses" --no-memcard --stop-at-poll $to \
        --pc-log-words --pc-line-log "$work/words$name.csv" --pc-line-start-route-tick "$start" >/dev/null 2>&1
}
windows=""
for spec in "$@"; do
    IFS=: read -r p from to name <<<"$spec"
    count "$p" "${from:-2400}" "${to:-3400}" "${name:-$p}" &
    # The window is named by its map (the overlay manifest lists each map's code kits).
    map=$(awk -v n=$((p + 1)) 'NF && $1 !~ /^#/ {i++; if (i == n) {print $1; exit}}' "$repo/host/hl-content/map-list.txt")
    windows="$windows $map:${name:-$p}"
    while [ "$(jobs -r | wc -l)" -ge "${LAYOUT_JOBS:-4}" ]; do sleep 5; done
done
wait
words=""
for w in $windows; do words="$words --window ${w%%:*} $work/words${w#*:}.csv"; done
cd "$repo/.psoxide"
# shellcheck disable=SC2086
cargo run --release -q -p psoxide-pgo -- layout "$repo/.hlpsx/hl-psx.map" \
    "$repo/game/target/mipsel-sony-psx/release/hl-psx.exe" $words \
    --overlays "$repo/.hlpsx/hl-psx.overlays" "$repo/game/pgo/hl-psx.layout"
echo "layout -> game/pgo/hl-psx.layout"

#!/bin/bash
# The bench hook of `psoxide-pgo ladder` (run by `cargo hl-build pgo`): build one hot call-site
# threshold the way it ships (I-cache layout collected on that very link) and print its frame
# rates as `score NAME VALUE` lines, higher is better.
#
# Needs PSOXIDE_PGO_THRESHOLD (set by the ladder), HL_DIR, HLPSX_FRONTEND, and the gate next to
# the frontend (or GATE). Set LAYOUT_JOBS=1 to run one emulator at a time.
# Leaves game/pgo/ as it found it; the layout collected for this rung
# is kept in .hlpsx/ladder/rung-N/hl-psx.layout for the caller to install if the rung is picked.
#
# Windows (polls after the first map load of the play-order map, intro disc):
#   c0a0, c0a0c, c1a1b and c4a3, polls +139..+1139;
#   chain  the Hazard Course journey, flips/s over polls 1200..2380 and 1800..2380.
set -eu
repo=$(cd "$(dirname "$0")/.." && pwd)
cd "$repo"
threshold=${PSOXIDE_PGO_THRESHOLD:?run by psoxide-pgo ladder}
frontend=${HLPSX_FRONTEND:?set HLPSX_FRONTEND}
gate=${GATE:-$(dirname "$frontend")/psoxide-gate}
host=$repo/host/hl-build/target/release/hl-psx-build
work=$repo/.hlpsx/ladder/rung-$threshold
mkdir -p "$(dirname "$work")"
mkdir "$work" || { echo "rung already exists: $work" >&2; exit 1; }

# The shipped threshold and layout are put back when the bench ends, so a ladder run leaves
# the tree as it found it; the layout collected for this rung is kept in $work.
saved=$work/saved
mkdir -p "$saved"
cp game/pgo/hot-callsite-threshold "$saved/"
[ -f game/pgo/hl-psx.layout ] && cp game/pgo/hl-psx.layout "$saved/"
restore() {
    cp "$saved/hot-callsite-threshold" game/pgo/hot-callsite-threshold
    if [ -f "$saved/hl-psx.layout" ]; then cp "$saved/hl-psx.layout" game/pgo/hl-psx.layout; else rm -f game/pgo/hl-psx.layout; fi
}
trap restore EXIT
echo "$threshold" > game/pgo/hot-callsite-threshold
rm -f game/pgo/hl-psx.layout
# stdout stays clean for the score lines: the build logs go to files.
"$host" pack --no-intro --half-life "$HL_DIR" > "$work/pack1.log" 2>&1
LAYOUT_JOBS=${LAYOUT_JOBS:-2} scripts/collect-layout.sh 0 6 11 12 18 20 23 56 60 88 94 0:760:1760:0b 94:1030:2030:94b 3:900:1500 15:900:1500 > "$work/collect.log" 2>&1
cp game/pgo/hl-psx.layout "$work/hl-psx.layout"
"$host" pack --half-life "$HL_DIR" > "$work/pack2.log" 2>&1
grep -h "PGO shipped\|RAM budget" "$work/pack2.log" >&2 || true

cue=$repo/dist/hl-psx.cue
map=$repo/.hlpsx/hl-psx.map
vm=$(awk '$5 == "hl_psx::VM_ENTRY" {print $1; exit}' "$map")
[[ $vm =~ ^[0-9a-fA-F]+$ ]] || { echo "no VM_ENTRY in $map" >&2; exit 1; }
watch=$(printf '%x' "$((16#$vm + 8))")
rustc -O --edition=2021 scripts/layout-window.rs -o "$work/windows"
"$work/windows" > "$work/order"
source scripts/layout-headers.sh
read_layout_addresses "$map"

# fps over polls anchor+139..anchor+1139 after the first load of play-order map $1.
window() {
    local name=$1 p=$2 pulses ids
    pulses="0x0008@100+8,0x0008@170+8,$(scripts/mapnav.sh "$p" 1100)"
    local launch=("$frontend" launch --path "$cue" --embedded-playtest --steps 4000000000
        --pad-pulses "$pulses" --route-log "$work/$name.csv" --route-watch-u32 "0x$watch"
        --no-memcard --stop-at-poll 2400)
    watch_layout_headers "$work/order" "$p" "$name"
    nice -n 10 "${launch[@]}" > "$work/$name.log" 2>&1 ||
        { tail -n 12 "$work/$name.log" >&2; return 1; }
    awk -F, -v score="$name" -v anchor="ram_$watch" -v ids="$ids" -v from=139 -v to=1139 \
        -f scripts/layout-check.awk "$work/$name.csv" > "$work/$name.score"
}
pair() {
    local left right failed=0
    if [[ ${LAYOUT_JOBS:-2} == 1 ]]; then
        window "$1" "$2"
        window "$3" "$4"
        return
    fi
    window "$1" "$2" & left=$!
    window "$3" "$4" & right=$!
    wait "$left" || failed=1
    wait "$right" || failed=1
    return "$failed"
}
pair c0a0 0 c4a3 94
pair c0a0c 3 c1a1b 15

# Bind the journey and all tape paths in the rung, including its overlay-dependent header.
toml=$work/tests/chain-hazard.toml
mkdir -p "$work/tests/chain"
cp tests/chain/map-ids.txt "$work/tests/chain/"
rustc -O --edition=2021 tests/chain/hlroute.rs -o "$work/hlroute"
"$work/hlroute" build tests/chain/hazard.route "$work" "$toml" \
    --map "$map" --symbols "$map" --disc "$cue" >&2
"$gate" run "$toml" --no-hw --hardware real \
    --out "$work/chain" --tick-log "$work/chain.csv" > "$work/chain.log" 2>&1 ||
    { tail -n 12 "$work/chain.log" >&2; exit 1; }
for w in "1200 2380 chain" "1800 2380 chainlate"; do
    set -- $w
    awk -F, -v from="$1" -v to="$2" -v score="$3" -f scripts/layout-check.awk \
        "$work/chain.csv" > "$work/$3.score"
done
for n in c0a0 c4a3 chain chainlate c0a0c c1a1b; do
    read -r name value < "$work/$n.score"
    [ -n "$value" ] || { echo "no $n score" >&2; exit 1; }
    echo "score $name $value"
done

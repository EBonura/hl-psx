#!/bin/sh
# Keep the frame-timed PGO route intact. Read its controller steps up to
# the final stop, then continue on pad polls through the first map exit.
set -eu
cd "$(dirname "$0")"
awk '
NR == 1 {
    if ($1 != "@journey" || !index($0, "prologue=hazard") || index($0, "sync=")) exit 1
    print "@journey name=hl-hazard-exit title=\"Hazard Course from title through the t0a0a vent\" sync=poll " substr($0, index($0, "prologue="))
    next
}
$1 == "@checkpoint" { last = $2 }
$1 == "@stop" {
    if (last != "duck-course-done" || stop) exit 1
    stop = 1
    next
}
stop && NF && $1 !~ /^#/ { exit 1 }
{ print }
END { if (!stop) exit 1 }
' hazard.route
cat <<'ROUTE'

  # Run south, crouching while airborne at each of the three hurdles.
  @face 1018 right
  @align f40 sym=LOGIC_PLAYER_POS size=4 signed=true offset=0 lo=2260 hi=2280 timeout=150
  @hold s127 until sym=LOGIC_PLAYER_POS size=4 signed=true offset=8 op=le value=1750 timeout=300
  @checkpoint combo-ready
  # Named light styles 36..41, 43..45 and 47..49 occupy slots 5..10,
  # 12..14 and 16..18. Ignore unrelated lights and door indicators.
  @assert expr="(u32(LIGHTSTYLE_ACTIVE_MASK) & 489440) == 2016"
  2 s127 jump
  13 s127 duck
  @checkpoint jump1
  @hold s127 until sym=LOGIC_PLAYER_POS size=4 signed=true offset=8 op=le value=1490 timeout=200
  2 s127 jump
  12 s127 duck
  @hold s127 until sym=LOGIC_PLAYER_POS size=4 signed=true offset=8 op=le value=1153 timeout=60
  2 s127 jump
  14 s127 duck
  @hold s127 until sym=LOGIC_PLAYER_POS size=4 signed=true offset=8 op=le value=972 timeout=45
  @align f40 sym=LOGIC_PLAYER_POS size=4 signed=true offset=0 lo=2272 hi=2288 timeout=100
  @hold s127 until sym=LOGIC_PLAYER_POS size=4 signed=true offset=8 op=le value=745 timeout=90
  @checkpoint combo-door
  @assert expr="(u32(LIGHTSTYLE_ACTIVE_MASK) & 489440) == 30688"
  # Head west. Alternate between the far and near ends of the pads.
  # Let the sideways slide finish before taking the next run-up.
  @align s-40 sym=LOGIC_PLAYER_POS size=4 signed=true offset=8 lo=682 hi=696 timeout=100
  @hold f-127 until sym=LOGIC_PLAYER_POS size=4 signed=true offset=0 op=le value=1936 timeout=90
  2 f-127 jump
  10 f-127 duck
  @checkpoint pad1
  @hold f-127 until sym=LOGIC_PLAYER_POS size=4 signed=true offset=0 op=le value=1700 timeout=65
  @hold s127 until sym=LOGIC_PLAYER_POS size=4 signed=true offset=8 op=le value=613 timeout=45
  20
  2 f-127
  2 f-127 jump
  12 f-127 duck
  @hold f-127 until sym=LOGIC_PLAYER_POS size=4 signed=true offset=0 op=le value=1390 timeout=65
  @hold s-127 until sym=LOGIC_PLAYER_POS size=4 signed=true offset=8 op=ge value=657 timeout=45
  20
  2 f-127
  2 f-127 jump
  12 f-127 duck
  @hold f-127 until sym=LOGIC_PLAYER_POS size=4 signed=true offset=0 op=le value=1148 timeout=65
  @align s-40 sym=LOGIC_PLAYER_POS size=4 signed=true offset=8 lo=615 hi=640 timeout=100
  @hold f-127 until sym=LOGIC_PLAYER_POS size=4 signed=true offset=0 op=le value=915 timeout=210
  @checkpoint td7-passed
  @assert expr="(u32(LIGHTSTYLE_ACTIVE_MASK) & 489440) == 489440"
  # Beyond td7, jump early enough to duck under the vent ceiling.
  @align f40 sym=LOGIC_PLAYER_POS size=4 signed=true offset=0 lo=876 hi=888 timeout=110
  @hold s127 until sym=LOGIC_PLAYER_POS size=4 signed=true offset=8 op=le value=552 timeout=55
  2 s127 jump
  31 s127 duck
  @wait sym=WORLD_ARENA offset=4 size=4 op=eq value=8900 timeout=1500
  30 duck
  @checkpoint t0a0a
  @assert sym=WORLD_ARENA offset=4 size=4 op=eq value=8900
  @assert expr="i16(LOGIC_PLAYER_HEALTH) == 100"
  @stop
ROUTE

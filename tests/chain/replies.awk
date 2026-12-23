# Start with the same tram and reception inputs as the chapter test.
# Try every refusal, then ask once more to start a second cycle.
# Each speech voice keeps its speaker, the line it plays and the tick it ends
# (MOUTHS: bytes 0, 1 and the u16 at 2 of each 4-byte entry). The line is the
# base cue or one of the group's staged alternates (voice_window::EXTRA).
# The remaining bits in DECLINE_LEFT track the actual random choices.
# A guard or scientist in a scripted sentence (sched::TALK bits 136 until
# sched::TALK_UNTIL) refuses +use, as m_useTime does, so each request waits
# until no speaker of either group holds one.
function says(k, cond) {
    return "(u8(MOUTHS[" 4 * k "]) == u8(TALKING_PROP) && " cond ")"
}
function heard(k, line, cue, lo, hi) {
    line = "u8(MOUTHS[" (4 * k + 1) "])"
    return says(k, "(" line " == u8(MAP_TALK_IDS[" cue "]) || (" line " >= " lo " && " line " < " hi "))")
}
function until(k) {
    return says(k, "u16(MOUTHS[" (2 * k + 1) "]) > u16(SIM_NOW)")
}
function replies(group,    i,n,kind,cue,remaining,lo) {
    n = 4 + group
    lo = 96 + 3 * group
    kind = group ? "scientist" : "guard"
    cue = 2 + group * 3
    for (i = 1; i <= n + 1; i++) {
        remaining = i > n ? n - 1 : n - i
        print "  @wait expr=\"count(i in 0..113: u8(PROP_KIND[i]) < 2 && (u8(sched::TALK[i]) & 136) == 136 && u16(sched::TALK_UNTIL[i]) > u16(SIM_NOW)) == 0\" timeout=600"
        print "  2 use"
        print "  @checkpoint " kind "-decline-" i
        print "  @assert expr=\"let p = u8(TALKING_PROP) in p < 113 && u8(PROP_KIND[p]) == " (1 - group) " && (u8(PROP_OCC_VIS[p]) & 4) == 0\""
        print "  @assert expr=\"u8(MAP_TALK_IDS[" cue "]) < 64 && (u8(sched::TALK[u8(TALKING_PROP)]) & 136) == 8 && (" heard(0, "", cue, lo, lo + n - 1) " || " heard(1, "", cue, lo, lo + n - 1) ")\""
        print "  @assert expr=\"" until(0) " || " until(1) "\""
        print "  @assert expr=\"let left = u8(DECLINE_LEFT[" group "]) in left < " (2 ^ n) " && count(i in 0.." n ": (left >> i) & 1) == " remaining "\""
        print spaced ? "  65" : "  6"
    }
}
$1 == "@journey" {
    if (!index($0, "prologue=new_game") || !index($0, "sync=poll")) exit 1
    print "@journey name=hl-replies title=\"Declining to follow in Anomalous Materials\" " substr($0, index($0, "prologue="))
    next
}
$1 == "map" { room = $2 }
{ print }
room == "c1a0" && $1 == "3" && $2 == "use" {
    if (getline != 1 || $0 !~ /^[[:space:]]*180[[:space:]]*$/) exit 1
    print
    print "  1"
    replies(0)
    # Walk around the desk. Face the nearest side of the scientist's
    # bounding box at eye level once the player is within use range.
    print "  9 s127"
    print "  2 f127 s-30"
    print "  7 f127"
    print "  5"
    print "  @aim near=240 kind=0"
    print "  5 f127"
    print "  6"
    print "  @face 2048 left"
    print "  @level"
    # Walking round the desk can bump the scientist, and a pushed talker
    # moves away (PROP_STATE 4 and 5, CTalkMonster's slMoveAway). Let him
    # stop, face him again and close in to use range before asking.
    print "  @wait expr=\"count(i in 0..113: u8(PROP_KIND[i]) == 0 && u8(PROP_STATE[i]) >= 4 && u8(PROP_STATE[i]) <= 5) == 0\" timeout=300"
    print "  @aim near=300 kind=0"
    print "  @level"
    print "  @hold f60 until expr=\"count(i in 0..113: u8(PROP_KIND[i]) == 0 && (let dx = i32(PROP_POS[3 * i]) - i32(LOGIC_PLAYER_POS[0]), dy = i32(PROP_POS[3 * i + 2]) - i32(LOGIC_PLAYER_POS[2]) in dx * dx + dy * dy) <= 4900) > 0\" timeout=60"
    replies(1)
    print "  @stop"
    done = 1
    exit
}
END { if (!done) exit 1 }

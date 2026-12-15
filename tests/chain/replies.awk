# Start with the same tram and reception inputs as the chapter test.
# Try every refusal, then ask once more to start a second cycle.
# TALKING_VOICE holds the base cue even when a staged alternate plays.
# The remaining bits in DECLINE_LEFT track the actual random choices.
function replies(group,    i,n,kind,cue,remaining) {
    n = 4 + group
    kind = group ? "scientist" : "guard"
    cue = 2 + group * 3
    for (i = 1; i <= n + 1; i++) {
        remaining = i > n ? n - 1 : n - i
        print "  2 use"
        print "  @checkpoint " kind "-decline-" i
        print "  @assert expr=\"let p = u8(TALKING_PROP) in p < 113 && u8(PROP_KIND[p]) == " (1 - group) " && (u8(PROP_OCC_VIS[p]) & 4) == 0\""
        print "  @assert expr=\"u8(MAP_TALK_IDS[" cue "]) < 64 && u8(TALKING_VOICE) == (192 | u8(MAP_TALK_IDS[" cue "]))\""
        print "  @assert expr=\"u16(TALKING_CUE_END) > u16(SIM_NOW)\""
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
    replies(1)
    print "  @stop"
    done = 1
    exit
}
END { if (!done) exit 1 }

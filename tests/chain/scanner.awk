# Derive a separate controller journey from the same walk to the scanner.
# LIVE_PROPS = 128 minus 15 carry slots. The current speaker must own the
# follow flag (4) and reply with the scientist's use cue (table indices
# 3 and 4 with TALKING_VOICE_CUE | TALKING_VOICE_AUTONOMOUS set).
function reply(label, following, cue) {
    print "  @checkpoint " label
    print "  @assert expr=\"u8(TALKING_PROP) < 113 && (u8(PROP_OCC_VIS[u8(TALKING_PROP)]) & 4) == " following "\""
    print "  @assert expr=\"u8(MAP_TALK_IDS[" cue "]) < 64 && u8(TALKING_VOICE) == (192 | u8(MAP_TALK_IDS[" cue "]))\""
}
$1 == "@journey" {
    if (!index($0,"prologue=")) exit 1
    print "@journey name=hl-scanner title=\"Scientist follow, stop and follow again to the retinal scanner\" " substr($0,index($0,"prologue="))
    next
}
$1 == "@checkpoint" && $2 == "console-room" { scanner = 1 }
scanner && $1 == "3" && $2 == "use" {
    use = $0
    print
    if (getline != 1 || $0 !~ /^[[:space:]]*10[[:space:]]*$/) exit 1
    print
    if (!single) {
        reply("scientist-follow", 4, 3)
        print use
        print
        reply("scientist-stop", 0, 4)
        print use
        print
    }
    reply("scientist-rejoin", 4, 3)
    scanner = 0
    recruited++
    next
}
{ print }
$1 == "@checkpoint" && $2 == "retinal-door-open" {
    print "  @assert sym=ENT_PHASE offset=256 size=4 op=ge value=4096"
    print "  @stop"
    done = 1
    exit
}
END { if (recruited != 1 || !done) exit 1 }

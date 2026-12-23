# Share the chapter walk up to the Anomalous Materials reception area.
# In c1a0 the named seated speakers occupy slots 0..2. The participants
# behind the glass are arguments (7) and argumentg (8). Check coordinates
# as well as IDs so an unrelated voice near the marker cannot pass. A line is
# heard when one of the two speech voices (MOUTHS: speaker byte 0, line byte 1
# of each 4-byte entry) plays it in that speaker's mouth.
function says(p, cue) {
    return "((u8(MOUTHS[0]) == " p " && u8(MOUTHS[1]) == " cue ") || (u8(MOUTHS[4]) == " p " && u8(MOUTHS[5]) == " cue "))"
}
function line(label, p, x, y, cue, target) {
    print "  @checkpoint " label
    print "  @assert expr=\"" says(p, cue) " && (u8(sched::TALK[" p "]) & 8) != 0 && u16(sched::TALK_UNTIL[" p "]) > u16(SIM_NOW)\""
    print "  @assert expr=\"i32(PROP_POS[" 3*p "]) == " x " && i32(PROP_POS[" (3*p+2) "]) == " y " && u8(TALK_TARGET[" p "]) == " target "\""
}
$1 == "@journey" {
    if (++headers != 1 || $0 !~ / prologue=new_game( |$)/ || $0 !~ / sync=poll( |$)/) exit 1
    print "@journey name=hl-lobby" (retry ? "-retry" : "") " title=\"Anomalous Materials greetings and conversation\" " substr($0, index($0, "prologue="))
    next
}
$1 == "map" { room = $2 }
{ print }
room == "c1a0" && $1 == 17 && $2 == "f-127" && $3 == "s-80" {
    if (retry) {
        # Take the west corridor into the scientist's visibility set.
        # In room 12, argue_1 is logic record 110. Its three-second
        # refire plus half a second puts the next attempt at most 70 ticks on, and a
        # found speaker rearms it at most 120 on (its line plus the refire).
        print "  9 f127"
        print "  10"
        print "  27 s-127"
        print "  @checkpoint pending-retry"
        print "  @assert expr=\"u8(LOGIC_KIND[110]) == 31 && u8(LOGIC_STATE[110]) == 4 && u16(LOGIC_COUNTER[110]) == 1\""
        print "  @assert expr=\"u16(LOGIC_NEXT[110]) > u16(SIM_NOW) && u16(LOGIC_NEXT[110]) - u16(SIM_NOW) <= 70\""
        print "  12"
        print "  36 f-127"
        print "  @wait expr=\"" says(7, 27) "\" timeout=120"
        line("scientist-retry", 7, -364, -272, 27, 8)
        print "  @assert expr=\"u16(LOGIC_COUNTER[110]) == 0 && u16(LOGIC_NEXT[110]) > u16(SIM_NOW) && u16(LOGIC_NEXT[110]) - u16(SIM_NOW) <= 120\""
        print "  9 f-127"
        print "  10"
        line("reply", 8, -360, -316, 28, 7)
        print "  @wait expr=\"" says(7, 27) "\" timeout=180"
        print "  2"
        line("scientist-repeat", 7, -364, -272, 27, 8)
        print "  @stop"
        done = 1
        exit
    }
    # Cross trigger brushes 23, 24 and 25 from the aisle. Passing too
    # close to the first desk catches the chair and stops the walk.
    print "  @align s40 sym=LOGIC_PLAYER_POS size=4 signed=true offset=8 lo=310 hi=328 timeout=100"
    print "  @align f-40 sym=LOGIC_PLAYER_POS size=4 signed=true offset=0 lo=-860 hi=-845 timeout=120"
    print "  @hold s127 until sym=LOGIC_PLAYER_POS size=4 signed=true offset=8 op=ge value=414 timeout=80"
    print "  10"
    print "  @hold f-127 until sym=LOGIC_PLAYER_POS size=4 signed=true offset=0 op=ge value=-799 timeout=65"
    line("gmorn", 0, -762, 514, 20, 255)
    print "  10"
    print "  @hold f-127 until sym=LOGIC_PLAYER_POS size=4 signed=true offset=0 op=ge value=-638 timeout=65"
    line("bigday", 1, -598, 514, 21, 255)
    print "  10"
    print "  @align f-40 sym=LOGIC_PLAYER_POS size=4 signed=true offset=0 lo=-457 hi=-437 timeout=100"
    print "  @hold s-127 until sym=LOGIC_PLAYER_POS size=4 signed=true offset=8 op=le value=354 timeout=55"
    print "  9"
    print "  @hold f-127 until sym=LOGIC_PLAYER_POS size=4 signed=true offset=0 op=ge value=-421 timeout=35"
    line("sample", 2, -382, 286, 22, 255)
    print "  5"
    print "  2 f127"
    print "  12 s-127"
    print "  10"
    # The manager repeats every 26 seconds. Stay close enough to the glass
    # for the quiet lines to reach the player. Each one addresses slot 7.
    for (i = 28; i <= 30; i++) {
        print "  @wait expr=\"" says(8, i) "\" timeout=350"
        print "  2"
        line("argument-" i, 8, -360, -316, i, 7)
    }
    print "  @stop"
    done = 1
    exit
}
END { if (headers != 1 || !done) exit 1 }

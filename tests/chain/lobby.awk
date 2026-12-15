# Share the chapter walk up to the Anomalous Materials reception area.
# In c1a0 the named seated speakers occupy slots 0..2. The participants
# behind the glass are arguments (7) and argumentg (8). Check coordinates
# as well as IDs so an unrelated voice near the marker cannot pass.
function line(label, p, x, y, cue, target) {
    print "  @checkpoint " label
    print "  @assert expr=\"u8(TALKING_PROP) == " p " && u8(TALKING_VOICE) == " cue " && u16(TALKING_UNTIL) > u16(SIM_NOW)\""
    print "  @assert expr=\"i32(PROP_POS[" 3*p "]) == " x " && i32(PROP_POS[" (3*p+2) "]) == " y " && u8(TALK_TARGET[" p "]) == " target "\""
}
$1 == "@journey" {
    if (++headers != 1 || $0 !~ / prologue=new_game( |$)/ || $0 !~ / sync=poll( |$)/) exit 1
    print "@journey name=hl-lobby title=\"Anomalous Materials greetings and conversation\" " substr($0, index($0, "prologue="))
    next
}
$1 == "map" { room = $2 }
{ print }
room == "c1a0" && $1 == 17 && $2 == "f-127" && $3 == "s-80" {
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
        print "  @wait expr=\"u8(TALKING_PROP) == 8 && u8(TALKING_VOICE) == " i "\" timeout=350"
        print "  2"
        line("argument-" i, 8, -360, -316, i, 7)
    }
    print "  @stop"
    done = 1
    exit
}
END { if (headers != 1 || !done) exit 1 }

# awk -v early=0 -f tests/chain/locker-reply.awk tests/chain/break-room.route
# Repeat with early=1. We vary only the entry wait. At SIM 616, slot 7 asks
# slot 10 a question. The answer is due after 3 to 4 seconds, at the first
# animation end past the deadline. One route has an end too early to answer.
function check(expr) {
    print "  @assert expr=\"" expr "\""
}
function boundary(tick, label, timeout) {
    print "  @wait expr=\"u16(SIM_NOW) >= " tick + 2 "\" timeout=" timeout
    print "  @checkpoint " label
    check("u16(sched::WAIT_UNTIL[10]) == " tick)
}
function playing(i) {
    return "(u8(MOUTHS[" i "]) == 10 && u8(MOUTHS[" i+1 "]) == 16 && u16(MOUTHS[" i/2+1 "]) > u16(SIM_NOW))"
}
$1 == "@journey" {
    if (++headers != 1 || $0 !~ / prologue=segment segment_row=7 / || $0 !~ / sync=poll( |$)/) exit 1
    print "@journey name=hl-locker-seats title=\"Sitting scientists in lockers\" " substr($0, index($0, "prologue="))
    next
}
$1 == "map" { if ($2 != "c1a0d") exit 1; room = 1 }
room && !waited && $1 == 60 && NF == 1 {
    print (early ? "  60" : "  188")
    waited = 1
    next
}
{ print }
waited && $1 == "@hold" && $2 == "s70" && / offset=8 op=le value=1607 / {
    print "  @wait expr=\"(u8(PROP_DORMANT[10]) & 2) != 0\" timeout=950"
    print "  @checkpoint left-asks"
    check("u8(MOUTHS[0]) == 7 && u8(MOUTHS[1]) == 13")
    check("u16(SIM_NOW) >= 616 && u16(SIM_NOW) <= 618")
    check("u16(MOUTHS[1]) == 682 && u8(TALK_TARGET[10]) == 7")
    boundary(early ? 642 : 710, "sequence-end", 125)
    if (early) {
        check("(u8(PROP_DORMANT[10]) & 2) != 0 && u8(MOUTHS[0]) == 7")
        boundary(802, "second-end", 225)
    }
    check("(u8(PROP_DORMANT[10]) & 2) == 0")
    check(playing(0) " || " playing(4))
    print "  @stop"
    done = 1
    exit
}
END { if (headers != 1 || !done) exit 1 }

# First pass prints the tick at FROM. The full run must reach TO in a
# recognized room. During load, the header is overwritten while polls stop.
NR == 1 {
    for (i=1; i<=NF; i++) col[$i]=i
    tick=col["route_tick"]; polls=col["port1_polls"]
    n=split(ids, pairs, " ")
    if (!tick || !polls || !n) exit 1
    for (i=1; i<=n; i++) {
        split(pairs[i], part, "=")
        sub(/^0x/, "ram_", part[1])
        field[i]=col[part[1]]; id[i]=part[2]
        if (!field[i]) exit 1
    }
    next
}
{
    room=0
    for (i=1; i<=n; i++) if ($(field[i])==id[i]) room=i
    if (room && room!=last_room) {
        if (room!=last_room+1) bad=1
        last_room=room
    }
    if (to=="") {
        if ($polls>=from) {
            if (room && !bad) print $tick
            exit
        }
    } else if ($tick>=start) {
        if ($tick==start && room) seen=1
        if (!room && ($polls!=last || n==1)) bad=1
        last=$polls
    }
}
END { if (to!="" && (!seen || bad || !room || last<to)) exit 1 }

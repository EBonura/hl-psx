# First pass prints the tick at FROM. The full run must reach TO in a
# recognized room. During load, the header is overwritten while polls stop.
NR == 1 {
    for (i=1; i<=NF; i++) col[$i]=i
    tick=col["route_tick"]; polls=col["port1_polls"]
    # Rung scores use either frontend samples relative to the first VM
    # activation or the gate's absolute poll windows after a passed journey.
    if (score!="") {
        width=NF
        if (anchor!="") {
            vm=col[anchor]; flip=col["display_start_changed"]; cycles=col["bus_cycle_delta"]
            if (!vm || !tick || !polls || !flip || !cycles) exit 1
        } else {
            tick=col["tick"]; polls=col["polls"]; flip=col["flipped"]; cycles=col["cycle_delta"]
            if (!tick || !polls || !flip || !cycles) exit 1
            anchored=1
            next
        }
    }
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
    if (score!="") {
        if (NF!=width || $polls !~ /^[0-9]+$/ || $tick !~ /^[0-9]+$/ ||
            (NR>2 && ($polls<prev_poll || $tick!=prev_tick+1))) { bad=1; exit 1 }
        prev_tick=$tick; prev_poll=$polls
        if (!anchored) {
            v=$vm%256
            if (v!=q && v==1 && $polls>=100) { anchored=1; from+=$polls; to+=$polls }
            q=v
        }
        if (!anchored) next
        # A tick may sample multiple pad polls. Require consecutive ticks
        # bracketing the window, even if neither endpoint is sampled.
        if ($polls<from) before=1
        if ($polls>to) { complete=1; exit }
    }
    room=0
    for (i=1; i<=n; i++) if ($(field[i])==id[i]) room=i
    if (room && room!=last_room) {
        if (room!=last_room+1) bad=1
        last_room=room
    }
    if (score!="") {
        if ($polls<from) next
        if (anchor!="" && !room && ($polls!=last || n==1)) bad=1
        if ($flip !~ /^[01]$/ || $cycles !~ /^[0-9]+$/ || $cycles==0) bad=1
        last=$polls; rows++; flips+=$flip; elapsed+=$cycles
    } else if (to=="") {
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
END {
    if (score!="") {
        if (!before || !complete || bad || !flips || elapsed<=0 ||
            (anchor!="" && (!room || rows<900))) {
            print "invalid or incomplete scoring window: " score > "/dev/stderr"
            exit 1
        }
        printf "%s %.3f\n",score,flips*33868800/elapsed
    } else if (to!="" && (!seen || bad || !room || last<to)) exit 1
}

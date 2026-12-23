# Shared room checks for both capturing and scoring a layout. The caller
# supplies its own launch array and receives IDs for layout-check.awk.
read_layout_addresses() {
    read -r arena overlay_host < <(awk '
        $5=="hl_psx::WORLD_ARENA" {arena=$1}
        $5==".overlay.host" {host=$1}
        $5~/^\.overlay\.kit\./ {kits=1}
        END {print (arena ? arena : "-"), (kits ? host : "")}' "$1")
    [[ $arena =~ ^[0-9a-fA-F]+$ ]] || { echo "no WORLD_ARENA in $1" >&2; return 1; }
}

watch_layout_headers() {
    local order=$1 p=$2 name=${3:-} index map offset expected addr
    ids=""
    # The tram can cross two room boundaries while the menu selection stays 0.
    while read -r index map offset expected; do
        if [[ $index == "$p" && -n $name && $map != "$name" ]]; then
            echo "menu $p opens $map, expected $name" >&2
            return 1
        fi
        if [[ $overlay_host != "$arena" ]]; then offset=4; fi
        addr=$(printf '0x%x' "$((16#$arena + offset))")
        if [[ $ids != *"${addr}="* ]]; then launch+=(--route-watch-u32 "$addr"); fi
        ids="$ids $addr=$expected"
    done < <(awk -v n="$p" '$1==n || (n==0 && $1<=2)' "$order")
    [[ -n $ids ]] || { echo "unknown map $p" >&2; return 1; }
}

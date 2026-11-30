#!/bin/zsh
# Full inventory run: original-game tables, port tables for two refs, database, measure, summary.
#
#   run.sh <out dir> <valve dir> <sdk dir> <repo> <today ref> <today cook tree> <landed ref> <landed cook tree> \
#          [declared port-tasks.tsv] [chapter key, default C1A1TITLE]
#
# <valve dir> is the player's own Half-Life/valve (read in place). <sdk dir> is a checkout of
# the public Half-Life SDK (its dlls/ is scanned). A cook tree is a checkout built from that
# branch (its data/.hlpsx-cook.json, .hlpsx/reports and data/rooms are read), or `-`.
# Writes only under <out dir>; everything there derives from the original game's data, so
# keep <out dir> outside the repository.
set -eu
out=$1 valve=$2 sdk=$3 repo=$4 today=$5 tcook=$6 landed=$7 lcook=$8
decl=${9:-} chapter=${10:-C1A1TITLE}
here=${0:A:h}
mkdir -p $out
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$out/target}
cargo build --release --offline --manifest-path $here/Cargo.toml -j ${HL_INVENTORY_JOBS:-3}
bin=$CARGO_TARGET_DIR/release/hl-inventory
$bin extract $valve $sdk $repo $out/raw
$bin port $repo $today $tcook $out/port-today ${decl:+$decl}
$bin port $repo $landed $lcook $out/port-landed ${decl:+$decl}
zsh $here/build-db.sh $out $today $landed $chapter
for s in whole uc; do
  $bin measure $out/inventory.db $out/measure-$s $s
done
sqlite3 $out/inventory.db < $here/summary.sql >| $out/summary.tsv
sqlite3 $out/inventory.db < $here/audits.sql >| $out/audits.tsv
mkdir -p $out/B
for t in class_cov key_cov level_cov edge_cov seq_cov event_cov script_cov sound_cov sentence_cov monster_ai gaps; do
  sqlite3 -header -separator $'\t' $out/inventory.db "select * from $t" >| $out/B/$t.tsv
done
print "done: $out/summary.tsv"

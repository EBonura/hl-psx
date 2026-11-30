#!/bin/zsh
# Build the inventory database from the generated tables.
#
#   build-db.sh <inventory dir> <today ref> <landed ref> <chapter key of the filtered view>
#
# <inventory dir> holds raw/ (hl-inventory extract) and one port-*/ directory per measured
# git ref (hl-inventory port). The database is written to <inventory dir>/inventory.db and
# derives from the original game's data: keep it out of the repository.
set -eu
dir=$1 today=$2 landed=$3 chapter=$4
here=${0:A:h}
db=$dir/inventory.db
[[ -e $db ]] && mv -f $db $db.old
{
  print ".mode tabs"
  for f in $dir/raw/*.tsv; do
    print ".import $f ${f:t:r}"
  done
  typeset -A seen
  for p in $dir/port-*(/); do
    for f in $p/port_*.tsv; do
      t=${f:t:r}
      [[ $(wc -l < $f) -gt 1 ]] || continue
      if (( ${+seen[$t]} )); then
        print ".import --skip 1 $f $t"
      else
        print ".import $f $t"
        seen[$t]=1
      fi
    done
  done
  print "insert into settings values ('today', '$today'), ('landed', '$landed'), ('chapter', '$chapter');"
} >| $dir/import.sql
sqlite3 $db <<EOF
create table settings(key text primary key, value text);
.read $dir/import.sql
.read $here/coverage.sql
EOF
print "wrote $db"

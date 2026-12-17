#!/bin/bash
K=$(dirname $(readlink -f $0)); O=/tmp/s5v854r
for corp in hold nolateref; do f=$K/md-$corp.md; [ $corp = nolateref ] && f=$K/md-corpus-nolateref.md
 for w in 24 40; do for c in 100000 3 7 1; do for l in 853r 854r 854; do
  [ $c = 1 ] && [ $corp = nolateref ] && continue
  $K/s854.sh $l $O/$corp-$l-w$w-c$c $w $c $f >/dev/null 2>&1
 done; done; done; done
for l in 853r 854r; do for c in 100000 5; do $K/s854.sh $l $O/lateref-$l-w40-c$c 40 $c $K/md-lateref.md >/dev/null 2>&1; done; done
echo SWEEPDONE

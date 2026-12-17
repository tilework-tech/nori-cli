#!/bin/bash
K=$(dirname $(readlink -f $0)); O=/tmp/s5v854c
for w in 24 40; do for c in 100000 1 3 7 16; do for l in 853r 854r 854c; do
  $K/s854.sh $l $O/hold-$l-w$w-c$c $w $c $K/md-hold.md >/dev/null 2>&1; echo "$l w$w c$c" >> $O/progress
done; done; done
echo SWEEPDONE >> $O/progress

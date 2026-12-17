#!/bin/bash
K=$(dirname $(readlink -f $0)); OUT=$K/perf2/results.txt
for rep in 1 2 3; do for c in B E F G A; do for n in 1000 2000 3000; do for l in 853r 854r; do
  $K/s854perf.sh $l $K/perf2/$c$n.md $OUT >/dev/null
done; done; done; echo "rep $rep done" >> $K/perf2/progress.txt; done

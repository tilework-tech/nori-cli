#!/bin/bash
K=$(dirname $(readlink -f $0)); P=$HOME/org/workspace/cli/.worktrees/s5v-kit/perf2; OUT=$K/perf3/results.txt; mkdir -p $K/perf3
for rep in 1 2 3; do for n in 1000 2000 3000; do
  for l in 853r 854r 854c; do $HOME/org/workspace/cli/.worktrees/s5v-kit/s854perf.sh $l $P/G$n.md $OUT >/dev/null; done
  for c in B E F; do for l in 853r 854c; do $HOME/org/workspace/cli/.worktrees/s5v-kit/s854perf.sh $l $P/$c$n.md $OUT >/dev/null; done; done
done; echo "rep $rep done" >> $K/perf3/progress.txt; done
echo PERFDONE >> $K/perf3/progress.txt

#!/bin/bash
# Rerun recipe for the #854 retest fixes. Labels are build dirs under .worktrees/s5v-bins (see build.sh):
#   parent854 = 2b4a034 (#853), head854 = b8a656f (retested), fixed854 = 9f62d1b (fix).
# usage: TUI_SCRIPTS=... r3-all.sh <outdir>
K=$(dirname $(readlink -f $0)); O=${1:?outdir}; mkdir -p $O/narrow $O/hold $O/perf
for w in 24 40; do for c in 100000 1 3 7; do for l in parent854 head854 fixed854; do
  $K/s854.sh $l $O/narrow/$l-w$w-c$c $w $c $K/md-span-probe.md >/dev/null 2>&1
done; done; done
for l in parent854 head854 fixed854; do for c in G1000-gen B1000-gen; do
  $K/s854hold.sh $l $K/perf-corpora/$c.md $O/hold/$l-$c | tee -a $O/hold/hold.txt
done; done
for run in 1 2 3; do for c in A E F B G; do for n in 1000 2000 3000; do for l in parent854 fixed854; do
  $K/s854perf.sh $l $K/perf-corpora/$c$n-gen.md $O/perf/perf-raw.txt >/dev/null
done; done; done; done
echo ALLDONE

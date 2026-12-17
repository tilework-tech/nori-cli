#!/bin/bash
O=/tmp/s5v853c; K=$(dirname $0)
for th in dark light; do for m in tc 256 16; do
  for a in 0 1; do $K/s853c.sh 853r $O/853r-$a-$m-$th $a $m $th; done
  $K/s853c.sh 852 $O/852-0-$m-$th 0 $m $th
  $K/s853c.sh 853 $O/853-0-$m-$th 0 $m $th
  echo "done $m $th"
done; done

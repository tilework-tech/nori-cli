#!/bin/bash
# usage: render-light.sh <ansi> <cols> <rows>: render with the pane's light default colors (#f0efeb bg, #202020 fg)
R=/tmp/s5v-rskill/scripts/render-ansi.ts
in=$1; tmp=$(mktemp --suffix .ansi); perl -0pe 's/\n+\z//' "$in" > $tmp
S5V_BG=#f0efeb S5V_FG=#202020 bun $R --input $tmp --output "${in%.ansi}.png" --cols $2 --rows $3 >/dev/null && echo "${in%.ansi}.png"
rm -f $tmp

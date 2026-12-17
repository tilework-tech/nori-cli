#!/bin/bash
# usage: render.sh <ansi> <cols> <rows>  (strips trailing newline per project gotcha)
R=${GHOSTTY_CAPTURE:?path to tui-capture-with-ghostty-web}/scripts/render-ansi.ts
in=$1; tmp=$(mktemp --suffix .ansi); perl -0pe 's/\n+\z//' "$in" > $tmp
bun $R --input $tmp --output "${in%.ansi}.png" --cols $2 --rows $3 >/dev/null && echo "${in%.ansi}.png"
rm -f $tmp

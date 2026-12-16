#!/bin/bash
exec env -i PATH=/home/sprite/org/workspace/cli/.local/rec/npm/node_modules/.bin:/home/sprite/org/workspace/cli/.local/rec/pbin:/usr/bin:/bin HOME=/home/sprite/org/workspace/cli/.local/rec/home NORI_HOME=/home/sprite/org/workspace/cli/.local/rec/home/.nori-home TERM=xterm-256color COLORTERM=truecolor LANG=C.UTF-8 bash -c 'cd ~/nori-cli && exec nori'

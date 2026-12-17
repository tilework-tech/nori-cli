#!/bin/bash
# Usage: launch.sh <envfile|-> nori-args... ; sources synthetic mock settings, then runs nori.
[ "$1" != - ] && set -a && . "$1" && set +a; shift
exec "$NORI_BIN" "$@"

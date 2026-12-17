#!/usr/bin/env bash
set -euo pipefail
here=$(dirname "$(realpath "$0")")
prior="$here/../independent-retest-8365bb8e"
work=$(mktemp -d "$PWD/handoff.XXXXXX")
trap 'rm -rf "$work"' EXIT
cp "$prior/probe.sh" "$work/"
sed '/^for (const restart of /,$d' "$prior/probe.ts" > "$work/probe.ts"
cat "$here/check.ts" >> "$work/probe.ts"
bash "$work/probe.sh" "$@"

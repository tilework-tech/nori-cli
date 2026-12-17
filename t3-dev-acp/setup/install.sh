#!/bin/bash
# Download and checksum-verify the exact builds used in this check into $TEST_ROOT.
set -euo pipefail
: "${TEST_ROOT:?set TEST_ROOT to an empty scratch directory outside any repo}"
T3_TAG=v0.1.16
HR_TAG=handroll-v0.86.1-next.1
mkdir -p "$TEST_ROOT"/{dl/t3,dl/hr,t3,bin,home,t3home,logs,ws/synthetic-garden}
( cd "$TEST_ROOT/dl/t3" && gh release download "$T3_TAG" -R pingdotgg/t3code -p 't3-0.1.16-linux-x64.tar.gz' -p SHA256SUMS --clobber \
  && grep 't3-0.1.16-linux-x64.tar.gz' SHA256SUMS | sha256sum -c - )
( cd "$TEST_ROOT/dl/hr" && gh release download "$HR_TAG" -R tilework-tech/nori-handroll -p 'nori-handroll-0.86.1-next.1-linux-x86_64.tar.gz' -p checksums.txt --clobber \
  && grep linux-x86_64 checksums.txt | sha256sum -c - )
tar -xzf "$TEST_ROOT/dl/t3/t3-0.1.16-linux-x64.tar.gz" -C "$TEST_ROOT/t3"
tar -xzf "$TEST_ROOT/dl/hr/"nori-handroll-*.tar.gz -C "$TEST_ROOT/dl/hr" && cp "$TEST_ROOT/dl/hr/nori-handroll" "$TEST_ROOT/bin/"
# Synthetic workspace: no real data.
cd "$TEST_ROOT/ws/synthetic-garden"
git init -q
printf '# Synthetic Garden\n\nThrowaway synthetic workspace for the T3 Code ACP interop check.\n' > README.md
printf 'tomato\nbasil\nmarigold\n' > beds.txt
git add -A && git -c user.name=synthetic -c user.email=synthetic@example.invalid commit -qm "synthetic fixture"
"$TEST_ROOT/t3/t3-0.1.16-linux-x64/t3" --version
"$TEST_ROOT/bin/nori-handroll" --version

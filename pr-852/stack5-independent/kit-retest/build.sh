#!/bin/bash
# usage: s5v-build.sh <sha> <label>
set -eo pipefail
export CARGO_HOME=$HOME/.cargo RUSTUP_HOME=$HOME/.rustup PATH=$HOME/.cargo/bin:$PATH
export CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_INCREMENTAL=true CARGO_PROFILE_RELEASE_STRIP=false CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=false
cd ~/org/workspace/cli/.worktrees/s5v-rel/nori-rs
git checkout -q --detach "$1"
cargo build --release -j 8 -p nori-cli -p nori-tui -p mock-acp-agent 2>&1 | tail -3
mkdir -p ~/org/workspace/cli/.worktrees/s5v-bins2/$2
for b in nori nori-tui mock_acp_agent; do cp target/release/$b ~/org/workspace/cli/.worktrees/s5v-bins2/$2/ 2>/dev/null || true; done
git rev-parse HEAD > ~/org/workspace/cli/.worktrees/s5v-bins2/$2/SHA
ls -la ~/org/workspace/cli/.worktrees/s5v-bins2/$2

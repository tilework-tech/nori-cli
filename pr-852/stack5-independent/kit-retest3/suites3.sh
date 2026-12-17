#!/bin/bash
export CARGO_HOME=$HOME/.cargo RUSTUP_HOME=$HOME/.rustup PATH=$HOME/.cargo/bin:$PATH
cd ~/org/workspace/cli/.worktrees/s5v/nori-rs
git checkout -q --detach 06f591ba7; echo "HEAD $(git rev-parse HEAD)"
cargo build -j 8 -p nori-cli -p nori-tui -p mock-acp-agent 2>&1 | tail -1
echo "### nori-tui"; cargo test -j 8 -p nori-tui 2>&1 | grep -E '^test result|FAILED|panicked|failures:'
echo "### tui-pty-e2e"; cargo test -j 8 -p tui-pty-e2e --no-fail-fast -- --test-threads=6 2>&1 | grep -E '^test result|FAILED|failures:|^    [a-z_:]+$'
echo SUITESDONE

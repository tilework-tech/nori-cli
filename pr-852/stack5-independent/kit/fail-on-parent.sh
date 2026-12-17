#!/bin/bash
export CARGO_HOME=$HOME/.cargo RUSTUP_HOME=$HOME/.rustup PATH=$HOME/.cargo/bin:$PATH
export CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_INCREMENTAL=true CARGO_PROFILE_RELEASE_STRIP=false CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=false
cd ~/org/workspace/cli/.worktrees/s5v-rel/nori-rs
red(){ # parent head pkg test-target files...
  parent=$1; head=$2; pkg=$3; tt=$4; shift 4
  git checkout -q --detach $parent && git checkout -q $head -- "$@"
  echo "### RED $pkg/$tt on parent $parent with files from $head"
  cargo build --release -j 8 -p nori-cli -p nori-tui -p mock-acp-agent 2>&1 | tail -1
  cargo test --release -j 8 -p $pkg --test $tt 2>&1 | grep -E '^test |test result|error\[' | head -20
  git checkout -q -- . ; git reset -q --hard
}
red 6273b9c 1d1c02a tui-pty-e2e popup_cover tui-pty-e2e/tests/popup_cover.rs
red 90ac254e 1f12765e tui-pty-e2e config_refusal tui-pty-e2e/tests/config_refusal.rs mock-acp-agent/src/main.rs
red 1f12765e 6d88e358 nori-harness hook_context harness/tests/hook_context.rs

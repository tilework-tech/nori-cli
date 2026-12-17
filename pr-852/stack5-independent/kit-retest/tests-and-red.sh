#!/bin/bash
export CARGO_HOME=$HOME/.cargo RUSTUP_HOME=$HOME/.rustup PATH=$HOME/.cargo/bin:$PATH
cd ~/org/workspace/cli/.worktrees/s5v/nori-rs
git checkout -q --detach fc96d84a8; echo "HEAD $(git rev-parse HEAD)"
cargo build -j 12 -p nori-cli -p nori-tui -p mock-acp-agent 2>&1 | tail -1
echo "### nori-tui"; cargo test -j 12 -p nori-tui 2>&1 | grep -E '^test result|FAILED|panicked|failures:'
echo "### tui-pty-e2e"; cargo test -j 12 -p tui-pty-e2e --no-fail-fast -- --test-threads=6 2>&1 | grep -E '^test result|FAILED|failures:|^    [a-z_:]+$'
red(){ # base head filter impl-files...
  base=$1; head=$2; filt=$3; shift 3
  git checkout -q --detach $head && git checkout -q $base -- "$@"
  echo "### RED $filt: tests at $head, implementation files $* from $base"
  cargo test -j 12 -p nori-tui -- "$filt" 2>&1 | grep -E '^test |test result|error(\[|:)' | head -12
  git reset -q --hard
}
red fb26e1e1e 2b4a0340e changed_words_keep_their_emphasis tui/src/insert_history.rs tui/src/wrapping.rs
red 253082862 b8a656f6a streaming_cost_stays_linear_when_a_long_paragraph_opens_with_a_marker tui/src/markdown_stream/settled.rs tui/src/markdown_stream/split.rs
red 253082862 b8a656f6a a_long_paragraph_with_an_unclosed_marker_still_streams tui/src/markdown_stream/settled.rs tui/src/markdown_stream/split.rs
echo TESTSDONE

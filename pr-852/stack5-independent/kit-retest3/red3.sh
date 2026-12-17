#!/bin/bash
# Deterministic regression check at 7cddb49 against older implementations.
export CARGO_HOME=$HOME/.cargo RUSTUP_HOME=$HOME/.rustup PATH=$HOME/.cargo/bin:$PATH
K=$(dirname $(readlink -f $0))
cd ~/org/workspace/cli/.worktrees/s5v/nori-rs
F=tui/src/markdown_stream/incremental_tests.rs
NEW=a_long_paragraph_opening_with_a_marker_rerenders_only_its_last_lines
echo "### GREEN at 7cddb49"
git checkout -q --detach 7cddb49e0
cargo test -j 8 -p nori-tui -- markdown_stream 2>&1 | grep -E '^test result|FAILED|panicked'
for impl in b8a656f6a; do
  git checkout -q --detach $impl
  git show 7cddb49e0:nori-rs/$F > /tmp/new_incr.rs
  python3 $K/graft.py $F /tmp/new_incr.rs streaming_cost_stays_linear_when_a_long_paragraph_opens_with_a_marker $NEW
  echo "### RED: 7cddb49 test $NEW on implementation $impl"
  timeout 900 cargo test -j 8 -p nori-tui -- $NEW 2>&1 | grep -E '^test |test result|panicked|re-rendered|error(\[|:)' | head -12
  git reset -q --hard
done
echo "### RED: ae85c51 settled tests on implementation b8a656f"
git checkout -q --detach 7cddb49e0 && git checkout -q b8a656f6a -- tui/src/markdown_stream/settled.rs tui/src/markdown_stream/split.rs tui/src/markdown_stream.rs tui/src/markdown_stream/incremental_tests.rs
for t in a_short_span_crossing_the_held_window_streams_like_the_final_render a_long_run_of_hard_breaks_streams_like_the_final_render a_long_run_of_hard_breaks_reaches_history_while_it_streams; do
  cargo test -j 8 -p nori-tui -- $t 2>&1 | grep -E '^test |test result|error(\[|:)' | head -6
done
git reset -q --hard
echo RED3DONE

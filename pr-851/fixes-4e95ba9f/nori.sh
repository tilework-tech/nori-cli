#!/bin/bash
# Run the built nori in the synthetic proof home; the mock agent's stdin is teed.
export NORI_HOME=/home/sprite/org/workspace/.worktrees/fork-proof/fixes/home CODEX_HOME=/home/sprite/org/workspace/.worktrees/fork-proof/fixes/home PATH=$HOME/.cargo/bin:$PATH
export MOCK_ACP_AGENT_BIN=/home/sprite/org/workspace/.worktrees/fork-proof/fixes/bin/mock-tee.sh REAL_MOCK_BIN=$HOME/target-fork/debug/mock_acp_agent MOCK_WIRE_LOG=/home/sprite/org/workspace/.worktrees/fork-proof/fixes/mock-wire.jsonl
cd /home/sprite/org/workspace/.worktrees/fork-proof/fixes/ws && exec env -u NO_COLOR COLORTERM=truecolor $HOME/target-fork/debug/nori --skip-trust-directory "$@"

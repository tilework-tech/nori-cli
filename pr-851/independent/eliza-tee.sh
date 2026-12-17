#!/bin/bash
# Record the JSON-RPC lines nori sends to ElizACP, then pass them through.
log=$1
tee -a "$log" | exec elizacp acp

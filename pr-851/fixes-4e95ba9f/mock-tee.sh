#!/bin/bash
# Record the JSON-RPC lines nori sends to the mock agent, then pass them through.
tee -a "${MOCK_WIRE_LOG:-/dev/null}" | exec "$REAL_MOCK_BIN" "$@"

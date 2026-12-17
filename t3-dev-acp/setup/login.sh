#!/bin/bash
# Sign the isolated profile in to Dev through Handroll's normal email login,
# then select the dev organization. Credentials come from the environment
# (DEV_EMAIL / DEV_PASSWORD) and are never echoed.
set -euo pipefail
: "${TEST_ROOT:?}"; : "${DEV_EMAIL:?}"; : "${DEV_PASSWORD:?}"
run() { env -i HOME="$TEST_ROOT/home" PATH=/usr/bin:/bin NORI_NO_ANALYTICS=1 "$TEST_ROOT/bin/nori-handroll" "$@" </dev/null; }
run login --method email --email "$DEV_EMAIL" --password "$DEV_PASSWORD" || true   # exits 1 asking for --org when the account has several
run login --org dev
chmod 600 "$TEST_ROOT/home/.nori-config.json"

#!/bin/bash
# Plain launch: unmodified T3 bound to loopback, isolated HOME and data dir.
# T3 prints a one-time pairing URL; pair the browser with it. Do not expose the port.
: "${TEST_ROOT:?}"
exec env -i HOME="$TEST_ROOT/home" PATH="$TEST_ROOT/bin:/usr/local/bin:/usr/bin:/bin" TERM=xterm-256color LANG=C.UTF-8 \
  "$TEST_ROOT/t3/t3-0.1.16-linux-x64/t3" serve --host 127.0.0.1 --port 3773 --base-dir "$TEST_ROOT/t3home" --log-level debug \
  "$TEST_ROOT/ws/synthetic-garden"

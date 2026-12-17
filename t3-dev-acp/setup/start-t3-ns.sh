#!/bin/bash
# Namespaced launch used for the Native sessions import path.
# Dev reports every session's cwd as the remote machine's workspace (REMOTE_CWD),
# and T3 filters session/list by its local project path. This runs the same
# unmodified T3 in a private mount namespace where the synthetic workspace is
# bind-mounted at REMOTE_CWD, so the filter matches without exposing any real
# directory to T3. The host's view of REMOTE_CWD is unchanged.
: "${TEST_ROOT:?}"; : "${REMOTE_CWD:?e.g. the path shown as cwd by session/list}"
U=$(id -u); G=$(id -g)
exec unshare -rm --propagation private sh -c "mkdir -p '$REMOTE_CWD' 2>/dev/null; mount --bind '$TEST_ROOT/ws/synthetic-garden' '$REMOTE_CWD' && \
  exec unshare -U --map-user=$U --map-group=$G env -i HOME='$TEST_ROOT/home' PATH='$TEST_ROOT/bin:/usr/local/bin:/usr/bin:/bin' TERM=xterm-256color LANG=C.UTF-8 \
  '$TEST_ROOT/t3/t3-0.1.16-linux-x64/t3' serve --host 127.0.0.1 --port 3773 --base-dir '$TEST_ROOT/t3home' --log-level debug '$REMOTE_CWD'"

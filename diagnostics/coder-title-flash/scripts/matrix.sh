set -u
here=$(cd "$(dirname "$0")" && pwd); WORK=${WORK:-/tmp/coder-title-work}
S=${SCREEN_BIN:?set SCREEN_BIN to GNU screen 4.9}; C="-UxRRqc $here/coder-screen.conf"
export SYSSCREENRC=/nonexistent
for ps in true false; do for an in true false; do
  timeout 40 bash "$here/run-direct.sh" direct-ps$ps-anim$an $ps $an
  timeout 40 bash "$here/run-direct.sh" screen-ps$ps-anim$an $ps $an $S -S c$RANDOM $C
  timeout 40 bash "$here/run-direct.sh" screen-tmux-ps$ps-anim$an $ps $an $S -S c$RANDOM $C tmux -L t$RANDOM -f /dev/null new-session
  timeout 40 bash "$here/run-direct.sh" tmux-ps$ps-anim$an $ps $an tmux -L t$RANDOM -f /dev/null new-session
done; done
SYSSCREENRC=$here/debian-bookworm-etc-screenrc timeout 40 bash "$here/run-direct.sh" screen-debianrc-pstrue-animtrue true true $S -S c$RANDOM $C
echo MATRIX-DONE

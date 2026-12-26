#!/bin/bash
# run.sh <Loom checkout at the commit> <LoomDesktop program of that commit>
# Writes tests.log, app.log, sway.log, driver.log and the pictures into results/<short hash>. Needs only sway.
set -u
LOOM=$(cd "$1" && pwd) PROGRAM=$(realpath "$2") HERE=$(cd "$(dirname "$0")" && pwd)
OUT=$HERE/results/$(git -C "$LOOM" rev-parse --short=9 HEAD); mkdir -p "$OUT"
RUN=$(mktemp -d); chmod 700 "$RUN"; export XDG_RUNTIME_DIR=$RUN
printf 'xwayland disable\ndefault_border none\noutput HEADLESS-1 resolution 1280x720\nseat * pointer_constraint enable\n' > "$RUN/config"
APP= SWAY=
trap '[ -n "$APP" ] && kill $APP; [ -n "$SWAY" ] && kill $SWAY' EXIT
env -u WAYLAND_DISPLAY -u DISPLAY -u SWAYSOCK WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman sway -c "$RUN/config" > "$OUT/sway.log" 2>&1 &
SWAY=$!
S=
for _ in $(seq 50); do S=$(ls "$RUN" | grep -E '^wayland-[0-9]+$' | head -1); [ -n "$S" ] && break; sleep 0.1; done
[ -n "$S" ] || { echo "FAIL sway did not start"; cat "$OUT/sway.log"; exit 1; }
SWAYSOCK=$(ls "$RUN"/sway-ipc.*.sock | head -1); export SWAYSOCK WAYLAND_DISPLAY=$S GPUI_TEST_ISOLATED_DISPLAY=$S; unset DISPLAY
FAILED=0
step() { if [ "$1" = 0 ]; then echo "PASS $2"; else echo "FAIL $2"; FAILED=1; fi; }
test_rust() { (cd "$LOOM/Devkit/gpui" && cargo test --locked --features capture --lib --no-run && timeout 300 cargo test --locked --features capture --lib -- "$@"); }
test_rust wayland > "$OUT/tests.log" 2>&1; step $? "tests with a fake desktop"
test_rust sway_locks --ignored > "$OUT/sway-test.log" 2>&1; step $? "test in sway"
grep -hE '^test .*(ok|FAILED|ignored.*)$|^test result|panicked' "$OUT/tests.log" "$OUT/sway-test.log"
(cd "$HERE/driver" && cargo build -q) || { echo "FAIL the driver does not build"; exit 1; }
"$PROGRAM" "$HERE/look.loom" > "$OUT/app.log" 2>&1 &
APP=$!; sleep 6
(cd "$OUT" && "$HERE/driver/target/debug/driver" \
    at,600,300 wait,300 expect,0-before,turn=0,tilt=0,taps=0,locked=0,cursor=600 \
    lock expect,1-locked,turn=0,taps=0,locked=1,cursor=hidden \
    push,30,0 push,30,0 push,40,-10 expect,2-turned,turn=100,tilt=-10,taps=0,locked=1,cursor=hidden \
    push,3000,0 left expect,3-thrown-and-tapped,turn=3100,tilt=-10,taps=1,locked=1,cursor=hidden \
    right expect,4-released,turn=3100,locked=0,cursor=600 \
    push,50,0 expect,5-moved,turn=3100,locked=0,cursor=650 \
    lock push,100,0 expect,6-locked-again,turn=3200,locked=1,cursor=hidden \
    "run,swaymsg -q workspace 2 && sleep 0.5 && swaymsg -q workspace 1" expect,7-ended-by-the-desktop,turn=3200,locked=0) | tee "$OUT/driver.log"
step "${PIPESTATUS[0]}" "the app"
kill -0 $APP 2>/dev/null; step $? "the app still runs"
[ $FAILED = 0 ] && echo "ALL PASS" || echo "SOMETHING FAILED"
exit $FAILED

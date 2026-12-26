#!/bin/bash
# Usage: run.sh <Loom checkout at the commit> <LoomDesktop program>. Needs sway, grim is used for the pictures if it is there.
set -u
LOOM=$1 PROGRAM=$2 HERE=$(cd "$(dirname "$0")" && pwd)
RUN=$(mktemp -d); chmod 700 "$RUN"; export XDG_RUNTIME_DIR=$RUN
printf 'xwayland disable\noutput HEADLESS-1 resolution 1280x720\n' > "$RUN/config"
env -u WAYLAND_DISPLAY -u DISPLAY WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman sway -c "$RUN/config" > "$HERE/sway.log" 2>&1 &
SWAY=$!
trap 'kill $SWAY' EXIT
for _ in $(seq 50); do S=$(ls "$RUN" | grep -E '^wayland-[0-9]+$' | head -1); [ -n "$S" ] && break; sleep 0.1; done
export WAYLAND_DISPLAY=$S GPUI_TEST_ISOLATED_DISPLAY=$S; unset DISPLAY
(cd "$LOOM/Devkit/gpui" && cargo test --locked --features capture --lib -- pointer_lock activation && cargo test --locked --features capture --lib sway_locks -- --ignored) 2>&1 | tee "$HERE/tests.log" | grep -E '^test |test result|panicked'
(cd "$HERE/driver" && cargo build -q)
"$PROGRAM" "$HERE/look.loom" > "$HERE/app.log" 2>&1 &
APP=$!; sleep 5
SHOT() { echo "run,command -v grim >/dev/null && grim -c $HERE/$1.png"; }
"$HERE/driver/target/debug/driver" at,400,300 wait,300 "$(SHOT 0-before)" left wait,300 "$(SHOT 1-locked)" push,30,0 push,30,0 push,30,0 push,0,-10 wait,300 "$(SHOT 2-turned)" push,5000,0 left wait,300 "$(SHOT 3-thrown)" right wait,300 "$(SHOT 4-released)" push,50,0 wait,300 "$(SHOT 5-moved)"
kill $APP

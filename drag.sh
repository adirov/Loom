#!/usr/bin/env bash
set -eu
here=$(cd "$(dirname "$0")" && pwd)
program=$1
export LIBGL_ALWAYS_SOFTWARE=1
unset WAYLAND_DISPLAY
log=$(mktemp -d)
trap 'kill $app $other 2>/dev/null || true' EXIT
python3 "$here/target.py" 600 0 300 300 >> "$log/target" 2>&1 & other=$!
"$program" "$here/drag.loom" --size 500x300 --verbose > "$log/app" 2>&1 & app=$!
window=$(timeout 60 xdotool search --sync --onlyvisible --name 'Loom text drag' | head -1)
xdotool windowmove "$window" 0 0
sleep 3
xdotool windowfocus "$window" || true
eval "$(xdotool getwindowgeometry --shell "$window")"
echo "window at $X,$Y size ${WIDTH}x$HEIGHT"
row=$((Y + ${ROW:-$((HEIGHT / 2))}))
at() { xdotool mousemove "$1" "$2"; sleep 0.15; }
slide() { for x in "$@"; do at "$x" "$row"; done; }
word() { xdotool mousemove 200 $row click 1; sleep 0.3; xdotool key Home; xdotool key ctrl+shift+Right; sleep 0.3; }
whole() { xdotool mousemove 200 $row click 1; sleep 0.3; xdotool key ctrl+a; sleep 0.3; }
grab() { at 50 "$row"; xdotool mousedown 1; sleep 0.2; slide 55 60 80 200 400 480; }
out() { slide 520 560 620 700 720; sleep 0.5; }
drop() { xdotool mouseup 1; sleep 1; }
failed=0
expect() {
    if [ "$(cat "$log/target")" = "$2" ]; then echo "ok: $1"; else echo "FAILED: $1"; echo "wanted:"; echo "$2"; echo "got:"; cat "$log/target"; failed=1; fi
    : > "$log/target"
}
: > "$log/target"
word; grab; out; drop
moved=ABCDEFGHIJKLMNOP; rest=" two three four"
grep -q "$moved '" "$log/target" && { moved="$moved "; rest="two three four"; }
expect "a word goes out" "enter
drop
text '$moved'"
word; grab; out; xdotool key Escape; sleep 0.5; drop
expect "Escape cancels" "enter
leave"
whole; grab; out; drop
expect "the field kept its text" "enter
drop
text 'ABCDEFGHIJKLMNOP two three four'"
word; grab; out; slide 520 480 460 440; sleep 0.3; drop
expect "back over the window" "enter
leave"
whole; grab; out; drop
expect "the drop back moved the word" "enter
drop
text '$rest$moved'"
xdotool mousemove 200 $row click 1; sleep 0.3; xdotool key ctrl+z; sleep 0.3
whole; grab; out; drop
expect "one undo step brings it back" "enter
drop
text 'ABCDEFGHIJKLMNOP two three four'"
kill -0 "$app" && echo "the app is still running"
[ $failed = 0 ] || { echo "app log:"; tail -40 "$log/app"; }
exit $failed

#!/bin/bash
# old against new text of numbers, file sizes and durations, then instructions per call
set -e
cd "$(dirname "$0")"
swift --version 2>&1 | head -2
swift build -c release 2>&1 | tail -3
B=.build/release/fmtcheck
$B check 1
c() { valgrind --tool=callgrind --callgrind-out-file=/dev/null "$B" "$@" 2>&1 >/dev/null | awk '/Collected/{print $4}'; }
for l in en_US ru_RU; do for w in integer fraction size20 sizeNew durationWarm; do for m in old new; do a=$(c $m $w 500 $l); b=$(c $m $w 2500 $l); echo "$l $w $m $(( (b-a)/2000 ))"; done; done; done

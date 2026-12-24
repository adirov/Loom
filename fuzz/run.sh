#!/bin/bash
# Compares the old and the new text morph on random texts. Needs only Swift 6. Usage: ./run.sh [seconds per seed] [seeds]
cd "$(dirname "$0")" || exit 1
swift build -c release --jobs 2 || exit 1
bin=$(swift build -c release --show-bin-path)/MorphFuzz
status=0
for seed in $(seq 1 "${2:-6}"); do "$bin" "$seed" "${1:-30}" || { status=1; echo "seed $seed FAILED"; }; done
"$bin" bench
[ $status = 0 ] && echo "ALL EQUAL" || echo "DIFFERENCES FOUND"
exit $status

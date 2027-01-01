#!/bin/sh
# Times every benchmark scene. Two builds did the same work where bytes and hash agree, so that a
# change is measured by running this before and after it.
# Run it on a quiet machine. Arguments: scene names (all when none).
set -eu
cd "$(dirname "$0")/.."
cargo build --quiet --release -p bench
bench=target/release/bench
[ $# -gt 0 ] || set -- $($bench)
printf '%-22s %12s %12s %12s %12s  %s\n' scene 'p50 µs' 'p99 µs' 'bytes' 'B/frame' hash
for scene; do
    case $scene in
        *600x180) warm=50 frames=300 ;;
        diff-different | *1920x540) warm=5 frames=60 ;;
        *) warm=200 frames=2000 ;;
    esac
    $bench "$scene" $warm $frames | awk -v scene="$scene" '{
        printf "%-22s %12.1f %12.1f %12d %12d  %s\n", scene, $1 / 1000, $2 / 1000, $4, $6, $5
    }'
done

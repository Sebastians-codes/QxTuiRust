#!/bin/sh
# Times every benchmark scene in the C# original (native) and in the port, and fails when the
# port is slower, writes different bytes, or allocates where the original doesn't.
# Run it on a quiet machine. Arguments: scene names (all when none).
set -eu
cd "$(dirname "$0")/.."
scripts/oracle.sh
cargo build --quiet --release -p parity --bin bench
cs=parity/.out/QxTui.Tests
rs=target/release/bench
[ $# -gt 0 ] || set -- $($rs)
failed=0
printf '%-22s %12s %12s %6s %12s %12s\n' scene 'C# p50 µs' 'Rust p50 µs' ratio 'C# B/frame' 'Rust B/frame'
for scene; do
    case $scene in
        *600x180) warm=50 frames=300 ;;
        diff-different | *1920x540) warm=5 frames=60 ;;
        *) warm=200 frames=2000 ;;
    esac
    # a look- scene has no twin, so no verdict against the C#: beside it, the original's time for
    # its own look, whose dim hides the page and so does far less (see bench/overlays.rs)
    look=0
    twin=$scene
    case $scene in look-*) look=1 twin=overlay-${scene#look-} ;; esac
    a=$($cs bench "$twin" $warm $frames)
    b=$($rs "$scene" $warm $frames)
    echo "$a $b" | awk -v scene="$scene" -v look=$look '{
        verdict = ""
        if (!look && ($4 != $10 || $5 != $11)) verdict = " DIFFERENT BYTES"
        else if (!look && $7 > $1) verdict = " SLOWER"
        if ($6 == 0 && $12 > 0) verdict = verdict " ALLOCATES"
        note = look ? " (C#: its own look)" : ""
        printf "%-22s %12.1f %12.1f %6.2f %12d %12d%s%s\n", scene, $1 / 1000, $7 / 1000, $7 / $1, $6, $12, verdict, note
        exit verdict != ""
    }' || failed=1
done
exit $failed

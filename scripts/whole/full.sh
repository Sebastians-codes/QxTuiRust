#!/bin/sh
# The whole run, the most telling part first: NVIDIA at 200x60, NVIDIA at 600x180 without the old
# hyq, then AMD at 200x60 for the scenes of input. Three rounds in shuffled order; on NVIDIA up to
# three more where two columns are close and can't yet be told apart.
# Needs the machine alone. Stop it with `touch OUT/stop` (the run going on finishes) or a TERM,
# and start it again with the same arguments to go on. It ends with 3 when stopped.
#     full.sh HYQ-IN-USE HYQ-MAIN HYQ-MAIN-COMMIT OUT
set -eu
run="$(dirname "$0")/run.py"
child=
trap 'kill -TERM "$child" 2>/dev/null || exit 3' TERM INT HUP

part() {
    python3 -W ignore "$run" --hz 144 --samples 20 --rounds 3 --max-rounds 6 "$@" &
    child=$!
    # a signal ends the wait before run.py has put its windows away
    while :; do
        code=0
        wait "$child" || code=$?
        kill -0 "$child" 2>/dev/null || return "$code"
    done
}

without_old=hc,hr,hz,gc,gr,fc,fr,ac,ar,ho,hp
part --installed "$1" --main "$2" --main-commit "$3" --out "$4" --cards nvidia --sizes 200x60
part --installed "$1" --main "$2" --main-commit "$3" --out "$4" --cards nvidia --sizes 600x180 \
    --columns "$without_old"
part --installed "$1" --main "$2" --main-commit "$3" --out "$4" --cards amd --sizes 200x60 \
    --columns "$without_old" --scenes keys,scroll,hover,popup,picture --max-rounds 3

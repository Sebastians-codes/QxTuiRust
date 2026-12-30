#!/bin/sh
# The whole run: NVIDIA at both sizes, three rounds with the order turned, then AMD, one round.
# Needs the machine alone. Stop it with `touch OUT/stop` (the run going on finishes) or a TERM,
# and start it again with the same arguments to go on.
#     full.sh HYQ-IN-USE HYQ-MAIN HYQ-MAIN-COMMIT OUT
set -eu
run="$(dirname "$0")/run.py"
# a stop asked for between the two parts must not let the second start
python3 -W ignore "$run" --installed "$1" --main "$2" --main-commit "$3" --out "$4" \
    --cards nvidia --sizes 200x60,600x180 --hz 144 --samples 40 --rounds 3 | tee "$4.nvidia.log"
grep -q '^stopped' "$4.nvidia.log" && exit 0
python3 -W ignore "$run" --installed "$1" --main "$2" --main-commit "$3" --out "$4" \
    --cards amd --sizes 200x60 --hz 144 --samples 40 --rounds 1

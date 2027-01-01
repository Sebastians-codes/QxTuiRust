#!/bin/sh
# Builds the program the whole-package timing runs. Then: scripts/whole/run.py (see there).
set -eu
cd "$(dirname "$0")/.."
cargo build --release -p qxtui --example whole

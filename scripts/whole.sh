#!/bin/sh
# Builds what the whole-package timing runs: the C# program, native, from the pinned commit, and
# its twin in Rust. Then: scripts/whole/run.py (see there).
set -eu
cd "$(dirname "$0")/.."
scripts/oracle.sh
dotnet publish parity/whole/whole.csproj -c Release -r linux-x64 -o parity/.out-whole \
    -p:QxTuiRef="$PWD/parity/.ref" --nologo -v quiet
cargo build --release -p qxtui --example whole

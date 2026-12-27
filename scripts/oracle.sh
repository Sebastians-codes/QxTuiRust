#!/bin/sh
# Builds the oracle: the C# QxTui at the pinned commit, exported into parity/.ref (the C# repository
# itself is only read), and the program in parity/oracle that answers scripts with it.
set -eu
cd "$(dirname "$0")/.."
commit=$(cat parity/REFERENCE)
repo=${QXTUI_CS:-$HOME/source/projects/QxTUI}
if [ "$(cat parity/.ref/commit 2>/dev/null)" != "$commit" ]; then
    rm -rf parity/.ref
    mkdir -p parity/.ref
    git -C "$repo" archive "$commit" src/QxTui README.md | tar -x -C parity/.ref
    echo "$commit" > parity/.ref/commit
fi
dotnet publish parity/oracle/oracle.csproj -c Release -r linux-x64 -o parity/.out \
    -p:QxTuiRef="$PWD/parity/.ref" --nologo -v quiet

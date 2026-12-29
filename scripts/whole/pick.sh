#!/bin/sh
# The "shell" of a trial's panes: it runs what stands in the folder's file, then stays.
sleep 0.5
[ -f cmd ] && sh ./cmd
exec sleep 3600

#!/usr/bin/env bash
# W7.T0.a gate: mozjs is named only under engine/js/src/sm/. Red on any hit elsewhere in engine/js/src.
hits=$(grep -rln 'mozjs::' "$(dirname "$0")/../engine/js/src" | grep -v '/engine/js/src/sm/' || true)
if [ -n "$hits" ]; then echo "RED: mozjs:: outside engine/js/src/sm/:"; echo "$hits"; exit 1; fi
echo "GREEN: mozjs:: confined to engine/js/src/sm/ ($(grep -rl 'mozjs::' "$(dirname "$0")/../engine/js/src/sm" | wc -l) files)"

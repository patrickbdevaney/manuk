#!/bin/bash
# W7.H2.a gate: the AccessKit bridge + macOS adapter compile for aarch64-apple-darwin.
# Needs: rustup target add aarch64-apple-darwin. Exit 0 only if accesskit_macos was actually checked.
set -e
cd "$(dirname "$0")/.."
out=$(cargo check --manifest-path tests/macos-a11y-check/Cargo.toml --target aarch64-apple-darwin 2>&1) || { echo "$out" | tail -20; echo "MACOS-CHECK FAIL"; exit 1; }
cargo tree --manifest-path tests/macos-a11y-check/Cargo.toml --target aarch64-apple-darwin -i accesskit_macos >/dev/null 2>&1 || { echo "MACOS-CHECK FAIL: macOS adapter not in the build"; exit 1; }
echo "MACOS-CHECK PASS (aarch64-apple-darwin: shell/src/a11y_bridge.rs + accesskit_macos)"

#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

CLANG="${UCELL_CLANG:-clang}"
export UCELL_CLANG="$(command -v "$CLANG")"

cargo build --locked -p ucellc -p ucell-vm-actor-bridge-demo --bins

TARGET_DIR="$(cargo metadata --locked --no-deps --format-version 1 | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
COMPILER="$TARGET_DIR/debug/ucellc"
DEMO="$TARGET_DIR/debug/native_hot_upgrade"

WORK_ROOT="$TARGET_DIR/native actor smoke linux/$$"
mkdir -p "$WORK_ROOT"
trap 'rm -rf "$WORK_ROOT"' EXIT

V1="$WORK_ROOT/v1"
V2="$WORK_ROOT/v2"
MIGRATION="$WORK_ROOT/code-change"

"$COMPILER" actor-stackless-llvm-build examples/vm-actor-bridge/program.cer Counter 1 "$V1"
"$COMPILER" actor-stackless-llvm-build examples/vm-actor-bridge/program-v2.cer Counter 2 "$V2"
"$COMPILER" actor-stackless-llvm-build examples/vm-actor-bridge/program-code-change.cer Counter 2 "$MIGRATION"

timeout 30s "$DEMO" "$COMPILER" "$V1" "$V2" "$WORK_ROOT/run" "$MIGRATION"
echo "Native VM upgrade passed on Linux."

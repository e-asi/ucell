#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

CLANG="${UCELL_CLANG:-clang}"
export UCELL_CLANG="$(command -v "$CLANG")"

cargo build --locked -p ucellc -p cer-native-upgrade --bins

TARGET_DIR="$(cargo metadata --locked --no-deps --format-version 1 | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
COMPILER="$TARGET_DIR/debug/ucellc"
TEST_BIN="$TARGET_DIR/debug/guest_code_change"

WORK_ROOT="$TARGET_DIR/guest-code-change-linux/$$"
mkdir -p "$WORK_ROOT"
trap 'rm -rf "$WORK_ROOT"' EXIT

KEY="$WORK_ROOT/development-only.key"
python3 -c 'import sys; open(sys.argv[1], "wb").write(bytes([73]*32))' "$KEY"
chmod 600 "$KEY"

BUILD_TARGET="$WORK_ROOT/build"

run_profile() {
  local name="$1"
  local gen_cmd="$2"
  local entry="$3"
  local src_base="$4"
  local dir="$WORK_ROOT/${name//:/-}"
  mkdir -p "$dir"
  for version in 1 2; do
    local source="examples/cer-native-upgrade/${src_base}-v${version}.cer"
    local project="$dir/v${version}"
    "$COMPILER" "$gen_cmd" "$source" "$entry" "$version" "$project"
    cargo build --release --manifest-path "$project/Cargo.toml" --target-dir "$BUILD_TARGET"
    local lib_name
    lib_name="$(python3 -c 'import re,sys; m=re.search(r"(?m)^name\s*=\s*\"([^\"]+)\"", open(sys.argv[1]).read()); print(m.group(1).replace("-", "_"))' "$project/Cargo.toml")"
    local so="$project/actor.so"
    cp "$BUILD_TARGET/release/lib${lib_name}.so" "$so"
    "$COMPILER" actor-arb-sign "$source" Checkpoint "$version" "$name" "$project" "$so" x86_64-unknown-linux-gnu LOCAL-GUEST-TEST "$KEY" "$version" "$dir/v${version}.arb"
  done
  "$TEST_BIN" "$name" "$dir"
}

run_profile "sync" "actor-llvm-generate" "Checkpoint" "guest-sync"
run_profile "hybrid" "actor-hybrid-llvm-generate" "Checkpoint" "guest-hybrid"
run_profile "async:ReadLater" "actor-async-llvm-generate" "Checkpoint.ReadLater" "guest-hybrid"
echo "GuestV1 code_change Linux gate passed."

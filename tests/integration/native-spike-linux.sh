#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo build --release -p cel-native-guest --target-dir target/guest-v1
cargo build --release -p cel-native-guest --features state-v2 --target-dir target/guest-v2
cargo run --release -p native-hot-upgrade -- \
    target/guest-v1/release/libcel_native_guest.so \
    target/guest-v2/release/libcel_native_guest.so

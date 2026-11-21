#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo build -p native-async-guest --release
cargo run -p native-async-demo -- target/release/libnative_async_guest.so

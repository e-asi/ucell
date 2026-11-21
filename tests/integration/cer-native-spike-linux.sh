#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo run -p ucellc -- actor-build examples/cer-player/v1.cer Player 1 target/cer-player-v1
cargo run -p ucellc -- actor-build examples/cer-player/v2.cer Player 2 target/cer-player-v2
cargo run -p cer-native-upgrade -- \
  target/cer-player-v1/target/release/libucell_generated_player.so \
  target/cer-player-v2/target/release/libucell_generated_player.so \
  target/cer-player-v1/initial-state.bin \
  target/cer-player-v1/message-catalog.bin \
  target/cer-player-v2/message-catalog.bin

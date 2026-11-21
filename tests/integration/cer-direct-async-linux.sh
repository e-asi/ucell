#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo run -p ucellc -- async-direct-build examples/continuations/native-source.cer Work 1 target/cer-direct-work
type_id="$(sed -n 's/^type_id=//p' target/cer-direct-work/async-schema.txt)"
if [[ -z "$type_id" ]]; then echo "missing direct native Actor type ID" >&2; exit 1; fi
cargo run -p native-async-demo -- target/cer-direct-work/target/release/libucell_direct_async_work.so "$type_id"

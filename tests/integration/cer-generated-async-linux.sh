#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo run -p ucellc -- async-build examples/continuations/native-source.cer Work 1 target/cer-async-work
type_id="$(sed -n 's/^type_id=//p' target/cer-async-work/async-schema.txt)"
if [[ -z "$type_id" ]]; then echo "generated Actor type ID missing" >&2; exit 1; fi
cargo run -p native-async-demo -- target/cer-async-work/target/release/libucell_async_work.so "$type_id"

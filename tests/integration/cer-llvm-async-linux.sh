#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo run -p ucellc -- async-llvm-build examples/continuations/native-source.cer Work 1 target/cer-llvm-work
type_id="$(sed -n 's/^type_id=//p' target/cer-llvm-work/async-schema.txt)"
if [[ -z "$type_id" ]]; then echo "LLVM native Actor type ID missing" >&2; exit 1; fi
cargo run -p native-async-demo -- target/cer-llvm-work/target/release/libucell_llvm_async_work.so "$type_id"

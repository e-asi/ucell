#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

CLANG="${UCELL_CLANG:-clang}"
TIMEOUT_SECONDS="${TIMEOUT_SECONDS:-10}"
export UCELL_CLANG="$(command -v "$CLANG")"

cargo build -q -p ucellc --locked

TARGET_DIR="$(cargo metadata --locked --no-deps --format-version 1 | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
UCELLC="$TARGET_DIR/debug/ucellc"
if [[ ! -x "$UCELLC" ]]; then
  echo "missing $UCELLC" >&2
  exit 1
fi

OUT="$TARGET_DIR/stdout-checks-linux/$$"
mkdir -p "$OUT"
trap 'rm -rf "$OUT"' EXIT

python3 - "$UCELLC" "$OUT" "$TIMEOUT_SECONDS" << 'PYEOF'
import os, subprocess, sys

ucellc, out_dir, timeout_s = sys.argv[1], sys.argv[2], int(sys.argv[3])

cases = [
    ("examples/hello-stdout/main.cer", b"hello from ucell\n"),
    ("examples/hello-stdout/multi.cer", b"[ucell] multiple strings!\n"),
    ("examples/hello-stdout/escapes.cer", b'q:"x" end'),
    ("examples/hello-stdout/numbers.cer", b"sum(10) = 45\nu64 max  = 18446744073709551615\nbool     = 1\n"),
    ("examples/user-types/main.cer", b"42"),
    ("examples/user-types/field-order.cer", b"21"),
    ("examples/collections/main.cer", "sum=8; 你好\n".encode("utf-8")),
    ("examples/collections/evaluation-order.cer", b"12i:11\n"),
    ("examples/collections/embedded-nul.cer", b"A\x00B"),
]

failed = 0
for idx, (src, expected) in enumerate(cases):
    stem = os.path.splitext(os.path.basename(src))[0]
    exe = os.path.join(out_dir, f"{idx:02d}-{stem}")
    build = subprocess.run([ucellc, "build", src, exe], capture_output=True, timeout=120)
    if build.returncode != 0:
        print(f"FAIL  {src}  [native build failed: {build.stderr.decode('utf-8', 'replace')}]")
        failed += 1
        continue
    run = subprocess.run([exe], capture_output=True, timeout=timeout_s)
    problems = []
    if run.returncode != 0:
        problems.append(f"exit={run.returncode}, expected 0")
    if run.stderr:
        problems.append(f"unexpected stderr: {run.stderr.decode('utf-8', 'replace')}")
    if run.stdout != expected:
        problems.append(f"stdout bytes differ: expected {expected.hex()}; got {run.stdout.hex()}")
    if not problems:
        print(f"PASS  {src} ({len(expected)} stdout bytes, empty stderr, exit 0)")
    else:
        failed += 1
        print(f"FAIL  {src}  [{'; '.join(problems)}]")

if failed:
    sys.exit(f"{failed} stdout case(s) failed")
print("Exact Linux stdout checks passed.")
PYEOF

# Native LLVM Actor example

This example exercises an experimental **direct LLVM compiled scalar
Actor handler**. The .cer source remains the single source of truth for
Actor state field IDs, message IDs, initial values, and handler bodies.

Run after the deferred build/test phase:

```shell
cargo run -p ucellc -- actor-llvm-generate examples/cer-llvm-actor/main.cer Wallet 1 /tmp/ucell-wallet-llvm
cargo run -p ucellc -- actor-llvm-build examples/cer-llvm-actor/main.cer Wallet 1 /tmp/ucell-wallet-llvm
```

On Windows, replace `/tmp/ucell-wallet-llvm` with a Windows path.
`actor-llvm-generate` only emits source; `actor-llvm-build` runs
Cargo and Clang and is intentionally **not** executed during the
current code-first phase.

Generated project files:

- `src/lib.rs`: canonical GuestV1 Rust ABI shim and state/method catalog
- `actor.ll`: LLVM machine code of typed scalar handlers
- `build.rs`: links the LLVM native object into the same cdylib
- `Cargo.toml`, `initial-state.bin`, `state-schema.txt`,
  `message-catalog.bin`: stable native type identity and wire metadata

The original `actor-generate` and `actor-build` commands remain
available as the Rust bootstrap fallback and should produce identical
state schemas/message catalogs for this subset.

Important limitations: no direct async handler LLVM lowering, custom
upgrade blocks, generic/aggregate state, arbitrary calls, and currently
bool short-circuit CFG is supported, but not indirect/foreign calls.
No native build, runtime test, hot-update
test, performance benchmark or DSO unload proof has been run.

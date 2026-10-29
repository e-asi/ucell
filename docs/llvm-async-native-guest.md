# LLVM native async GuestAsyncV1 adapter (source prototype)

The direct typed LLVM execution-core emitter now connects to a generated
Rust C-ABI bridge. The Rust shim only implements canonical ucell-schema
serialization, frame/version checks, correlation and typed effect/result
marshaling. Actual per-state arithmetic and return/await decisions are
compiled from typed .cer MIR into native LLVM IR.

Commands:

```sh
cargo run -p ucellc -- async-llvm-generate examples/continuations/native-source.cer Work 1 target/cer-llvm-work
cargo run -p ucellc -- async-llvm-build examples/continuations/native-source.cer Work 1 target/cer-llvm-work
```

Generated project contains `machine.ll`, `build.rs`, `Cargo.toml`,
`src/lib.rs` and `async-schema.txt`. Its build script uses clang to
compile PIC LLVM IR into an object and adds that object to the Rust cdylib.
The dynamic library exports synchronous rejecting `ucell_guest_v1` and
the actual `ucell_guest_async_v1` continuation entry point.

For the example, signed ARB packaging, CodeImage pinning, Actor mailbox
scheduling, two independent host-dispatched effects and expected result 43
use the existing native-async-demo harness:

```sh
bash scripts/cer-llvm-async-linux.sh
# or PowerShell:
./scripts/cer-llvm-async-windows.ps1
```

**These commands are acceptance scenarios, not run results.** No cargo,
clang, native loader or end-to-end tests have yet been executed. This
is only a restricted scalar backend: String, CFG short-circuit expressions,
nested await/control flow, complete ownership regions, native async frame
migration and full standard library remain unimplemented.

This bridge must still undergo full Windows/MSVC and Linux ABI/layout
verification, signed loader testing and sanitizer checks before production.

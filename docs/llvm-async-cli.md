# Direct typed async LLVM emitter — source-only integration

Run at final verification gate:

    cargo run -p ucellc -- emit-async-llvm examples/continuations/native-scalar-llvm.cer Work target/llvm-work.ll

The CLI emits a standalone LLVM *execution core* and a companion
`target/llvm-work.async-meta.txt` typed effect table (ordinals, argument
types and resume slots). It intentionally does **not** claim to produce a
signed, hot-reloadable Guest DLL/SO until the native `GuestAsyncV1`
bridge is linked and verified.

The LLVM core uses fixed-size scalar slot and effect arrays. The Host is
responsible for bounds validation, canonical serialized-frame conversion,
Actor identity, correlation, CodeImage residency and external-effect
dispatch. The compiler rejects unsupported semantics instead of falling
back to an unsafe integer reinterpretation.

No compilation or tests executed as instructed.

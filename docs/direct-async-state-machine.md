# Direct native scalar async state machine — incremental compiler backend

The compiler now has two distinct early native asynchronous profiles:

1. async-generate / async-build: historical AOT-packaged interpreter Guest.
2. async-direct-generate / async-direct-build: NEW direct native Rust
   state-machine Guest generated from ucellc-async-mir. It embeds neither
   the .cer source nor the parser/interpreter/runtime PlanMachine.

    cargo run -p ucellc -- async-direct-generate examples/continuations/native-source.cer Work 1 target/cer-direct-work

The direct backend generates statically typed Rust match(state) branches,
specialized scalar arithmetic with checked overflow/division, and canonical
byte frames. Await transitions encode their next state, live typed frame
slots and correlated request ID as canonical ucell-schema Records. On a
matching reply, the Host-provided Value is verified against the declared
resume slot type before compiled execution resumes.

The dynamic guest exports ucell_guest_async_v1 and a synchronous rejecting
stub for the current native loader. It uses only ucell-abi + ucell-schema.
It rejects unbounded CFG, arbitrary calls outside await, borrow/pointer
types, generic frame slots and large unsupported state machines.

Proposed final-gate Linux/Windows source-level runs:

    bash scripts/cer-direct-async-linux.sh
    ./scripts/cer-direct-async-windows.ps1

They invoke a signed native Guest through ReleaseManager with the same
two await effects and expect i64 43. NONE of these builds or runs has
been executed in the source-only phase.

This Rust-generated direct backend is an important *compiler* milestone,
but it is not yet LLVM-native code generation. The MIR's control-flow
semantics and frame schema still need stabilization and cross-compiler
ABI conformance before production use.

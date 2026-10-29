# Source-only final gate: .cer -> native async DLL/SO -> signed ARB

The generated async test source is:
examples/continuations/native-source.cer
- async fn Work() awaits double(21) and plus(doubled, 1).
- Its deterministic expected result is i64 43.

Linux:
    bash scripts/cer-generated-async-linux.sh

Windows:
    ./scripts/cer-generated-async-windows.ps1

These scripts are NOT EXECUTED during source-only development.

The scripts ask ucellc async-build to produce a Rust cdylib containing
the code-generated GuestAsyncV1 entry point, read its deterministic Actor
type ID from async-schema.txt, sign the resulting DLL/SO together with a
known DEVELOPMENT key, and load the signed library through ReleaseManager.
ReleaseManager validates type ID/version and activates the image.

The native async Host obtains a classified residency pin and executes
the frame through the Actor mailbox. The frame is canonical host-owned
bytes; two external effects are dispatched by the Host in separate
serialized Actor turns. It expects result 43.

This is a BOOTSTRAP AOT-packaged interpreter, not direct LLVM native
async lowering. No compiler/test/OS run has yet validated the scenario.

# Native guest C ABI v1.1 (provisional)

This ABI descriptor extends the previously experimental v1.0 table with
two fixed-width 64-bit state-type identity halves; the ABI minor is now 1.
The host loader rejects other minor versions rather than reading fields
beyond their guaranteed native table allocation. This is a breaking
experimental ABI change and is not advertised as a stable wire standard.

GuestV1 includes:
- magic [u8;8], abi_major u32 = 1, abi_minor u32 = 1
- state_schema u32, reserved u32 = 0
- state_type_lo u64, state_type_hi u64
- context pointer, handle fn, migrate fn

The actual state_type is u128 reconstructed from lo and hi. It MUST match
the trusted schema passed to the ReleaseManager; matching version alone
is insufficient, as different Actor types may both be schema version 2.
All pointers and length fields are process-local C ABI only; the native
library must never retain host output pointers after a call. The guest
must catch panic unwinding and must never throw across extern C.

Still missing: stable cross-compiler ABI conformance vectors, hardening
against malicious native dependencies, explicit callbacks/drop glue
registration and formally versioned C header. The v1.1 label is provisional
and does not certify production compatibility or safety.

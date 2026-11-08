# LLVM Guest frame identity v2

The native GuestAsyncV1 LLVM bridge now computes FRAME_ID with an
explicit domain-separated SHA256 over the verified typed-MIR plan
fingerprint, Actor type ID (u128 LE), schema version (u32 LE), and the
length-prefixed qualified function identifier.

This means two generated DLL/SO images with the same scalar source
body but different Actor type, schema version or module function name
cannot deserialize each other's suspended frames by accident. A bad
FRAME_ID yields the existing fail-closed continuation mismatch error.

The frame Record structure is unchanged, but old LLVM-v1 plan-only
FRAME_ID values are intentionally NOT accepted. Migration between
native Guest versions must be explicitly verified and applied under
the old signed release pin. Signed CodeImage residency remains
mandatory; a 32-byte digest is an identity check, not proof of trust.

Source tests compare type, version and qualified function identities;
none were compiled/executed.

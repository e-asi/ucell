# Signed native release and wire registry integration

A release is prepared only from a verified experimental ARB. The Host checks:
- trusted signer, release counter, runtime target and ABI major;
- complete canonical state schema definition and unique, typed field IDs;
- native GuestV1 table state schema VERSION and exact Actor TYPE ID;
- if present, signed metadata/message-catalog.bin consistency and compatibility
  against all retained signed message versions;
- CodeImage lifetime registry uniqueness, even if an earlier registered image
  has already been retired from the active release table but is still pinned.

Only after successful verification and protected staging/loading can the Host
admit the CodeImage and atomically install the complete new wire directory.
An Actor running the old code continues using its exact state version until
migrate_actor successfully commits both state and code under the Actor lock.
Messages adapt under that same lock to avoid send/upgrade races.

The ReleaseManager's wire_registry returns the shared directory. Catalog
sources are validated from signed ARB entries, not unsigned sidecar files.
The legacy handwritten native guest path may omit the catalog, but acquires
no versioned-wire interoperability contract.

This remains experimental. Multi-user filesystem/loader TOCTOU hardening,
dependency closure, durable replay/consensus, final canonical-CBOR ARB v1 and
full Windows/Linux verification are still outstanding.

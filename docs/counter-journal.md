# Release monotonic counter journal

ReleaseManager now opens a private append-only counter file beneath the trusted
native cache. Existing records must form a contiguous SHA256 hash chain.
During activation, the next release counter is fsync'ed before the release
becomes the active default. After restart, the minimum allowed counter is the
maximum of the operator-provided floor and the recovered local journal floor.

This is CRASH durability, not cryptographic protection from adversarial disk
rollback. Anyone who can restore an older filesystem snapshot can also restore
an older valid journal. For production, an independent durable high-watermark
in an access-controlled database, TPM monotonic storage or consensus-backed
lease is REQUIRED. No cross-process locking is implemented. The journal is
bounded to 8 MiB and fails closed on corruption or partial writes.

Current code has not been compiled or exercised per the source-only workflow.

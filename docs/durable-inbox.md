# Durable Actor request inbox (append-only local prototype)

ucell-inbox records per-Actor-generation request IDs and immutable canonical
suspended continuation frames. The journal uses a hash-linked sequence with
write_all + sync_all before exposing a state transition. Records are bounded
to 1 MiB; the journal has a 64 MiB cap and fails closed on truncation,
malformed transitions or hash mismatch.

Three durable phases:
1. Prepared: canonical frame and signed release ID stored before I/O.
2. IntentLogged: a sync'ed marker before dispatching the external effect.
   After a crash this phase is **Uncertain**; it is NOT automatically retried.
3. Committed: canonical response durably recorded and safe to replay for
   duplicate request IDs with the same request fingerprint.

The application must call mark_dispatched BEFORE executing an external
effect. If it calls the side effect first, this module cannot prevent
duplicates. It is NOT a transaction with the external service. Without an
idempotent external API or shared database transaction, an intent may have
succeeded or failed before a crash. Such requests need external
reconciliation and must not automatically repeat.

The API enforces strict actor generation + request-ID identity, release
identity, request fingerprint, and previously stored frame equality.
It tracks the original CodeImage release to restore exactly the
matching signed code. It does NOT keep that image loaded itself.

Security limits: the SHA256 chain detects accidental mutation/truncation
but does not defend against full filesystem rollback or an attacker with
filesystem write access. Multi-process writers require OS-exclusive locks,
durable directory creation, version fencing and/or external consensus.
A production implementation needs durable release pinning, retention,
compaction, OS hardening, metrics, and integration with Actor crash restart.

Source only; no compilation or tests performed.

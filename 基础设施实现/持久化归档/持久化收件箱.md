# Durable Actor request inbox (append-only local prototype)

ucell-inbox records per-durable-Actor-ID + incarnation request IDs and immutable canonical
suspended continuation frames. The journal uses a hash-linked sequence with
write_all + sync_all before exposing a state transition. Records are bounded
to 1 MiB; the journal has a 64 MiB cap and fails closed on partial-record truncation, malformed transitions or hash
mismatch. Removing a complete suffix of valid records cannot be detected
without an independently persisted high-watermark.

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

The persistent ActorKey uses a caller-managed stable u128 durable_id and
monotonic incarnation u64, NOT the process-local Runtime ActorId slot.
The Host must obtain and fence this identity from an authoritative durable
owner/cluster directory; creating an arbitrary stable ID is not sufficient
to prove distributed ownership. Journal v1 keys are not interoperable with
previous experimental slot-based drafts.

The inbox now acquires an OS advisory exclusive lock on the journal file
before replay and retains it for the lifetime of the open handle. A second
process trying to open the same file should receive Error::Locked on the
supported platforms. This is a single-machine coordination mechanism, NOT
cluster fencing or protection against a process bypassing file locking.

open_with_floor(path, min_sequence) rejects a journal whose fully validated
sequence is lower than a separately trusted external high-water mark.
sequence() exposes the latest fsynced record count. The caller must manage
that external authority: saving a floor inside the same directory as the
journal gives no adversarial rollback protection. The journal format and
hash domain remain experimental.

# PostgreSQL owner/segment authority — source milestone

Status: **prototype implementation, no compilation, CI, integration
test execution, real crash injection or production approval**.
Branch: `feature/runtime-s0`. Package:
`crates/ucell-postgres-authority`.

This is the first concrete external implementation of
`OwnerEpochAuthority + SegmentAuthority`. It uses PostgreSQL
**server-side row locks and conditional UPDATEs**, not the
filesystem's modification times or caller wall-clock time.
Every fsync-backed journal transition needs an independently
durable exact-chain-head CAS before the Actor is told it succeeded.

## Provisioning

1. Deploy an **independent** trusted PostgreSQL instance/cluster.
   Using the same unprotected local disk does not prevent rollback.
   Give the runtime a dedicated least-privilege role. Require
   authenticated TLS and protected PostgreSQL credentials. This
   library accepts a caller-configured `postgres::Client`; it does
   not automatically configure transport security.
2. Install `crates/ucell-postgres-authority/schema.sql` using a
   controlled schema migration. It creates one row per stable
   `(ActorKey.durable_id, ActorKey.incarnation)`. Identifiers,
   owner tokens, sequence numbers and generation counters use
   fixed-width BYTEA to retain their entire u64/u128 range
   (PostgreSQL signed BIGINT would silently cap valid values).
3. Require durable WAL and PostgreSQL **synchronous replication**
   before enabling authority failover. An asynchronously promoted
   replica can lose acknowledged owner/chain-head CAS transactions,
   defeating the security contract. Do not set
   `synchronous_commit=off` or use an asynchronous read replica
   as a lease source. Configure failover so two primaries cannot
   both claim authority.
4. Ensure that the selected Actor journal segment exists on storage
   available to any eligible recovering Host. CAS publication does
   **not** replicate the journal files themselves. Host failover
   without shared/replicated durable storage must refuse recovery.
5. Provide an **external CSPRNG** for a fresh nonzero u128 owner
   token on every claim. Never derive owner tokens from timestamps,
   fixed IDs, log sequence or process IDs. The operator is
   responsible for encrypting/restoring its secrets.

## Initial bootstrap and ownership

Before first managed use, stop/unown the Actor, verify the complete
original UCELINBX journal and independently trusted head. The
`PgAuthority::bootstrap(actor, path, head)` method reopens an
**existing** file in strict mode and verifies the entire hash chain
plus exact head before inserting a generation-one ledger row.
`ON CONFLICT DO NOTHING` never overwrites an existing authority
record or resets its owner epoch. Missing journals are not created.

```rust
use std::sync::Arc;
use std::time::Duration;
use ucell_inbox::{DurableInbox,OwnerFence};
use ucell_postgres_authority::PgAuthority;

// Client comes from an operator-managed TLS connection and role.
// let client: postgres::Client = ...;
let authority = Arc::new(PgAuthority::new(client));

let source = std::path::Path::new("/protected/ucell/inbox-0001.log");
// Only while the original Actor is stopped and no other owner active:
let original = DurableInbox::open_existing(source, trusted_min_sequence)?;
let head = original.checked_head()?;
drop(original);
authority.bootstrap(actor_key, source, head)?;

// Provide a fresh CSPRNG-issued nonce. No implicit token generator.
let owner = authority.claim(actor_key, fresh_token, Duration::from_secs(20))?;
let inbox = DurableInbox::open_latest_from_authority(
    owner, Arc::clone(&authority)
)?;
// inbox may now be shared via Arc, after external owner+generation+head
// binding has been installed by open_latest_from_authority().
```

A dedicated Host lease renewer must call
`authority.renew(owner, ttl)` while all native Actor/Effector work
remains in progress. Calls to `renew` cannot revive an expired lease:
a new owner must `claim` the next higher epoch and recover the
authority-selected journal head.

## Journal write acknowledgement and online rotation

`with_segment_authority(Arc<PgAuthority>)` binds an explicitly
opened journal to the exact published generation/path/head.
`open_latest_from_authority` installs this binding automatically.

Every `prepare`, `mark_dispatched`, `complete`, or checked
durable replay consults the selected segment as well as the owner
lease. For NEW transitions the sequence is:

```
validate current owner + generation/path/exact head
  -> append original hash-chained record
  -> sync_all(log file)
  -> PostgreSQL UPDATE ... WHERE owner/token/generation/old-head
  -> atomically advance (min_sequence, exact_sequence, exact_tip)
  -> return success to the Actor/Host
```

If PostgreSQL CAS fails, times out, disconnects, or returns an
ambiguous outcome AFTER the local fsync, the instance becomes
permanently poisoned. Do not treat the request as acknowledged.
The local log may be ahead of the externally pinned head, and the
Host MUST reconcile it before resuming. Never silently truncate
or discard such records: an external Effect may already exist.

`rotate_online_managed` creates/fsyncs a full retained-state
UCELSNAP successor, then conditionally replaces the external
generation/path/anchor and exact checkpoint head in a single
PostgreSQL UPDATE guarded by the previous exact head and lease.
The original log is never removed; existing Actor inbox references
remain usable. The next fsync-backed transition on the new file
calls `publish_head`, so the authority does not remain stuck at
the checkpoint baseline.

**No-pause and no-retention guarantees do not exist yet.**
The journal mutex covers checkpoint encoding and source/new-file
fsync, so long Actor histories may cause significant stalls.
Full-state snapshots preserve all unique request IDs, including
uncertain external Effects, and can still exceed the 64 MiB cap.

## Same-database business SQL fencing

`PgAuthority::with_fenced_sql(owner, closure)` starts a PostgreSQL
transaction, locks the exact Actor owner row with `FOR UPDATE`,
verifies the lease using server time, executes SQL supplied through
the **same transaction**, checks the lease again after the SQL,
and commits. Ownership claim/release and the fenced SQL operation
serialize through the same database row.

This only fences transactional work on **that same PostgreSQL
connection/database**. The closure must not call payment APIs,
enqueue external messages, launch detached tasks or mutate a
different database: those effects cannot be rolled back when the
transaction aborts. The API does not automatically deduplicate
the same request ID, so transactional idempotency keys still matter.

Other external Effect providers MUST implement an equivalent
epoch-at-commit check or a stronger idempotent/reconciliation
protocol. Returning `OwnerEpoch` from a Host accessor is not
itself proof of a valid lease.

## Failure and verification checklist

| Scenario | Required handling |
|---|---|
| Two Hosts claim same unexpired lease | Exactly one authority row owner |
| Expired lease / stale token | Old Host receives Fenced, new claim increments epoch |
| Same epoch, different active generation | Old segment writer immediately seals |
| Local fsync succeeded, external head CAS ambiguous | Poison writer; reconcile from authority, no acknowledgement |
| External CAS succeeded, local process crashes | Recover from full authoritative exact head |
| New segment file missing after CAS | Fail closed; never synthesize a blank segment |
| PostgreSQL promoted from stale async replica | Unsupported; synchronous durable HA required |
| Lease expires while SQL Effect runs | SQL transaction aborts; claim/revoke serialized by row lock |
| External side effect outside same database | Separate provider-side fencing mandatory |
| Windows directory durability / power loss | NOT validated; release gate remains OPEN |
| Unique request history exceeds checkpoint size | Capacity error; do not evict dedup evidence |

An ignored real-database test is provided in
`crates/ucell-postgres-authority/tests/postgres_cas.rs`. To run it
during the eventual final acceptance phase, use an isolated DB and
set `UCELL_TEST_PG_DSN`, then explicitly enable ignored tests.
It covers lease claims, renewal, stale owners, rolling generation
CAS, monotonic exact heads and same-DB transaction checks.
It has **not been run**.

Pending: high-availability/failover fault injection, actual
provider adapters, backup/restore and authority promotion
procedures, bounded independent lease renewal, SQL transaction
idempotency at request granularity, log orphan-tail reconciliation,
and multi-host availability/performance benchmarking.


## Single-record orphan-tail reconciliation follow-up

Source-only `DurableInbox::inspect_authoritative_tail` and
`adopt_single_tail_from_authority` now expose an explicit, externally
fenced read-only forensic classification and approval-gated CAS of ONE
complete orphan transition. No automatic replay or truncation occurs.
The `rotate_if_needed_managed` Host-polled threshold/savings guard
avoids non-beneficial compaction loops; it neither deletes segments nor
starts background automation. See `docs/durable-inbox-tail-recovery.md`.
No runtime acceptance has been performed.


## Same-PostgreSQL request-level idempotency (source-only)

`PgAuthority::execute_once_sql(owner, key, release_id,
request_fingerprint, effect)` runs the following operations
inside one PostgreSQL transaction, holding the exact Actor-owner
row lock for its entire duration:

1. Verify the current owner epoch/token and server-clock lease.
2. Look up `(actor_id, incarnation, request_id)` in the
   **permanent** `ucell_actor_effect_once` table.
3. On an existing entry, require the same release ID and fingerprint,
   and return `SqlOnceResult::Replayed(original_response_bytes)`.
   The business SQL callback is NOT invoked a second time.
4. On a new entry, invoke the callback ONCE using only the supplied
   transaction. Insert its bounded response, release and fingerprint
   into the same transaction as the business SQL mutations.
5. Recheck the lease at the commit boundary. Only a successful commit
   returns `SqlOnceResult::Executed(original_response_bytes)`.

The row is keyed by a stable Actor and request ID, **not** the
owner epoch; a later legitimate higher-epoch owner can replay the
original result after ambiguous acknowledgement without repeating
the same-database side effect. A conflicting release/fingerprint is
a hard `Error::Conflict`, never an overwrite or a second execution.

Response bytes are bounded to 1 MiB. The source API deliberately
does not erase idempotency records by age or by generation because
losing that evidence would permit later duplicate execution.

**Critical limitation:** this proves atomic once-per-key processing
only for SQL inside that SAME PostgreSQL transaction, assuming
a correctly durable, single-writer PostgreSQL authority. It does
NOT provide exactly-once network I/O, payments, other databases,
messages, local native callbacks or non-transactional operations.
A stored result must not be sent to the client ahead of the
transaction commit. On an ambiguous commit reply, the caller
must retry the original exact request under an authorized owner
and read the durable idempotency row, or preserve uncertainty.

Production deployment still needs authenticated request identity,
reconciliation of prior `IntentLogged` transitions, provider
idempotency retention policy, and independent high-availability
failure proofs. The ignored PostgreSQL integration fixture now
includes same-request replay, cross-epoch replay, fingerprint
conflict and lack of callback reexecution; it has NOT been run.


## Reviewed multi-record orphan CAS and positive-only SQL evidence

`PgAuthority::publish_reconciled_tail` conditionally updates
exact sequence+digest and the independent rollback floor in
**one database UPDATE**, provided the full 2–256 record suffix was
previously validated and reviewed under
`DurableInbox::adopt_reviewed_tail_from_authority`.
The PostgreSQL UPDATE also compares the unchanged owner token,
generation, previous exact chain head and server-clock lease.
No partially accepted suffix is externally visible. Local
`IntentLogged` transitions remain uncertain even after adoption.

`PgAuthority::confirmed_sql_response(owner,key,release_id,
fingerprint)` reads the original effect outcome from the permanent
same-PostgreSQL idempotency table through a fenced transaction.
A matching saved response is **positive proof** that the same-DB
business SQL committed; callers can supply this to a separate
authenticated `DurableWireGate::reconcile_with` verifier only
after matching original wire response identity and payload.
`None` is NOT proof of no execution, and this API cannot attest
payments, network calls, detached tasks or another database.
Conflicting release/fingerprint is a hard error.

Both reviewed multi-tail CAS and positive SQL lookup now have
source-only/ignored PostgreSQL fixtures. They have not been run;
network-partition, failover, power-loss and Windows/Linux checks
remain open.

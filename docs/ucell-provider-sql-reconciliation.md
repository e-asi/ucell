# Same-PostgreSQL Effect proof -> durable wire reconciliation

**Status:** source-only; not compiled, executed or approved for production.
Crate: `crates/ucell-provider-sql`. Branch: `feature/runtime-s0`.

## Purpose

A durable wire request has already persisted an `IntentLogged`
record, but the native Actor/SQL callback might have committed its
business transaction before the Host lost its response. Blind
reexecution can duplicate an external Effect; blindly returning
success can fabricate a result.

`PgAuthority::execute_once_sql` records the exact original response
in the permanent `ucell_actor_effect_once` ledger in the SAME
PostgreSQL transaction as business SQL, while fencing the current
owner epoch under an owner-row lock.

`ucell_provider_sql::reconcile_confirmed_sql` joins this positive
SQL evidence to the existing `DurableWireGate::reconcile_with`
flow. It never runs a native Handler, SQL mutation or external Effect.

1. Require the original journal entry to be `IntentLogged` and
   revalidate the canonical wire request fingerprint.
2. Require `OwnerEpoch.actor` to match the durable Actor identity
   of the gate; then read the original signed release ID from the
   stored inbox entry, not from the current default release.
3. Under a live PostgreSQL owner-row fence, read the permanent ledger
   for the identical Actor+request ID, original release and
   fingerprint. Missing entry means **still uncertain**, not
   permission to re-execute. Mismatches reject.
4. Decode the ledger's exact canonical `UCELRESP` packet and require
   success status and original Actor type, handler, client schema
   version and request ID.
5. Run `DurableWireGate::reconcile_with` using only the exact positive
   ledger bytes as evidence; the gate syncs the original committed
   packet in its journal before returning it.

The same Actor owner and segment authority MUST remain valid through
journal completion. The recommended Host path uses
`DurableInbox::open_latest_from_authority`, not an unfenced
standalone journal. A lease revocation between PostgreSQL lookup
and journal append causes the inbox to fail closed.

## Host-facing guarded execution

`GuardedSqlActor` combines the SAME `Arc<PgAuthority>` used for
transactional SQL, the current owner `LeaseSupervisor` and the
original `DurableWireGate`. It is not a replacement for the
DurableInbox and must be used only with a strong owner- and
segment-fenced journal.

```rust
let actor = GuardedSqlActor::new(
    authority.clone(), owner,
    Duration::from_secs(30),
    Duration::from_secs(5),
)?;
actor.heartbeat()?; // Host shared scheduler, including idle Actors
let once = actor.execute_wire_once(
    &gate, &wire, original_signed_release_id,
    |transaction| {
        // Business SQL must run exclusively through transaction.
        // Return the exact successful canonical WireResponse.
        execute_business_sql(transaction)
    },
)?;
let confirmed = actor.reconcile(&gate, &wire)?;
```

The execution API refuses requests not already in
`IntentLogged`, an Actor whose gate is not bound to the current
owner epoch, a different original signed release, or a mismatched
response Actor type, schema, handler, request ID or status.
`PgAuthority::execute_once_sql` either commits the exact original
successful wire packet with business SQL, or replays its existing
bytes without invoking the callback.

The guarded adapter's `heartbeat()` is explicitly driven by a
SHARED Host scheduler; creating the adapter does NOT create an
automatic background task. On a failed/ambiguous renewal, it
becomes permanently sealed and requires a new owner claim.
Network interruption and Host pause remain deployment concerns.

## Important boundaries

- SQL callback must store the **entire** canonical successful public
  `UCELRESP` packet as its idempotent transaction response, not
  only `Value` or an internal JSON/text result.
- **None** from `reconcile_confirmed_sql` means no positive
  PostgreSQL evidence was located. This does not imply nonexecution,
  because the Effect might be external, unknown, in progress or
  committed elsewhere.
- Failed/cancelled/rejected response packets are not promoted to
  proven successful SQL effects by this adapter.
- Strong end-to-end behavior depends on PostgreSQL durable WAL,
  synchronous failover and independently selected exact journal
  heads. The implementation does not make two independent storage
  systems into one distributed ACID transaction.
- Externally irreversible I/O outside the authority PostgreSQL DB
  needs its own provider-owned idempotency and epoch-at-commit
  verification. Simply forwarding the owner token is insufficient.

Source tests check response corruption, mismatch, status rejection
and an ignored isolated PostgreSQL request-to-Effect-to-proof-to-wire
replay flow. No tests were executed during this source-first pass.

## Host lease supervision

`ucell_postgres_authority::LeaseSupervisor<PgAuthority>` is a
fail-closed, Host-polled helper for a SHARED lease renewal scheduler.
Create it with a real owner, TTL at most 60 seconds, and a tick
interval at most one third of TTL. Call `tick()` periodically even
when the Actor mailbox is idle; call `verify_healthy()` before
admitting work or operating irreversible callbacks.

A failed or ambiguous lease renewal immediately seals this local
supervisor. A transient reconnection does **not** revive it; the Host
must stop admission, reconcile existing effects and claim a new
higher epoch through the authority service.

There is deliberately no per-Actor background thread or implicit
scheduler in this module. The actual shared Host scheduler,
monitoring, renewal jitter/backoff and production health gating are
still OPEN. The local monitor does NOT retroactively stop an
already-dispatched native callback: the provider must independently
fence stale owner epochs at its own commit point.


## One shared Host lease scheduler (source milestone)

`SharedLeaseScheduler<PgAuthority>` now replaces ad-hoc separate
heartbeat loops for multiple Actor owners. It is a bounded
round-robin registry of `Arc<LeaseSupervisor<PgAuthority>>` handles.
The Host polls a configured budget of owners per control-plane
turn; no thread is created for an individual Actor and database I/O
does not hold the registry mutex.

Register an Actor before exposing its provider Effect capability:

```rust
let scheduler = SharedLeaseScheduler::new(authority.clone(), 4096)?;
let guarded = GuardedSqlActor::new_registered(
    authority.clone(), &scheduler, owner,
    Duration::from_secs(30), Duration::from_secs(5),
)?;
let events = scheduler.poll(128); // Host control-plane, not Actor worker
```

A second owner for the same stable ActorKey is rejected, including
when the first owner has already failed. Explicitly call
`scheduler.retire(old_owner)` before registering a newly claimed
higher epoch. Retirement permanently fences the SAME Arc held by
the old `GuardedSqlActor`; the old capability cannot revive after a
transient PostgreSQL reconnection. A scheduler from a different
`Arc<PgAuthority>` is rejected even if the database configuration
strings happen to match.

`FencedDurableTcpHost` is the source-level network integration:
it only wraps an existing `DurableTcpService` if that service's
durable gate owner exactly matches a registered lease handle.
Each Host poll verifies that same lease and scheduler registration
BEFORE allowing any bounded TCP admissions. On failure it shuts
down the service's new network intake, permanently seals the local
handle and returns an error. In-flight `IntentLogged` requests stay
uncertain and must be reconciled under a new owner; it never
replays callbacks.

Production restrictions:
- Drive the shared scheduler independently of incoming traffic;
  do not block Erlang-like Actor worker threads on PostgreSQL.
- `LeaseSupervisor` now requires TTL between 3 and 60 seconds and
  tick intervals of at least 100 ms and at most TTL/3, avoiding
  sub-millisecond rounding which would invalidate safety checks.
- Registry capacity is bounded and ActorKey registration unique;
  a slow PostgreSQL call still blocks that particular Host poll,
  so real installations need a dedicated control-plane executor.
- A Host network wrapper cannot stop an irreversible callback that
  is already in flight. The EXTERNAL provider must independently
  reject stale owner epochs at its own commit point.
- The TCP listener remains unauthenticated without deployment-level
  TLS, peer identity, authorization and ActorKey binding.
- These source changes have NOT been compiled or exercised in real
  multi-node, network partition, Windows/Linux or crash/failover
  acceptance tests.


## Dedicated nonblocking LEASE control plane (source-only)

`LeaseControlPlane<A>::start(Arc<SharedLeaseScheduler<A>>)`
creates **one Host-level control thread**, not one thread per Actor.
The bounded channel accepts at most one queued lease poll command;
when already full, new poll requests coalesce instead of allocating
unbounded work. Poll reports have a bounded capacity of two batches.
When telemetry is not consumed, reports can be dropped; health/fencing
resides in the original shared `LeaseSupervisor` handles, not in
the optional report queue.

`FencedDurableTcpHost::poll_controlled(...)` sends a nonblocking
`request_poll(max_lease_checks)` to the worker. The foreground
Host checks only (a) that the current Actor is still bound to the
EXACT registered Arc lease and (b) `lease.check_local()`, using a
conservative `Instant` deadline. It does not issue an extra
PostgreSQL SELECT just to perform lease admission.

**Initial renewal is mandatory:** `LeaseSupervisor::new` now
performs a real external `renew_owner` to establish a full TTL,
measuring the safe local deadline from the time BEFORE the renewal
request, not its acknowledgement. The local deadline subtracts
a heartbeat interval as safety margin. Every successful renewal
updates that deadline from the time before its SQL request. Read-only
verification never extends it. A stalled/unresponsive worker, missed
deadline, concurrent owner retirement, or disconnected worker causes
immediate permanent LOCAL fencing. Releasing/retiring the old handle
does not authorize a new owner; the latter must claim a higher
epoch and recover its authoritative journal head.

`LeaseControlPlane::shutdown` immediately revokes all registered
local leases, closes the worker command channel and does not join a
potentially blocked PostgreSQL operation. The worker can only exit
when that operation returns, so configure finite PostgreSQL socket
and query timeouts; server-side owner fencing at COMMIT remains
mandatory. This prevents the shutdown path itself from blocking
Host retirement on an unavailable DB.

**Precise scope:** only the lease verification/renewal control work
has been moved to the dedicated worker. `DurableTcpService::poll`
still performs journal fsync, external exact-head CAS and execution
pump operations which CAN BLOCK. `GuardedSqlActor::execute_wire_once`
also runs synchronous PostgreSQL transactions. Do NOT advertise the
whole Host as nonblocking or zero-pause. Real deployments need a
dedicated durable I/O executor and backpressure for these workloads.

The shared scheduler now keys concurrent `in_flight` work by the
FULL original `OwnerEpoch`, so an old owner renewal completing
after retirement can neither clear nor overwrite the new owner's
in-flight marker. Registration checks conservative local expiry,
not only the atomic sealed bit.

Source tests cover local deadline expiry without a database call,
worker poll+shutdown, exact owner retirement, and bounded control
channels. No tests or cross-platform fault injection have run.

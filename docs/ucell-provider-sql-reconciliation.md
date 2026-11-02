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

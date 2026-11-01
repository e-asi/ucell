# Durable Wire ingress: request replay fence and committed responses

Branch: `feature/runtime-s0`  
State: **source implementation only**, not compiled or executed.

## Motivation

A retrying TCP/WebSocket/HTTP client may re-send a request after
connection loss. In-memory ActorRoutePump request-ID checks block
duplicates WHILE a request is active, but cannot survive process
restart. Naive automatic replay after an external Effect may duplicate
payments, database writes, notifications, etc.

The shared `ucell-inbox::DurableInbox` already implements a bounded
fsync-backed hash-chained journal with explicit uncertainty:
`Prepared -> IntentLogged -> Committed`. This milestone adds
`ucell-release::DurableWireGate`, a transport-facing adapter to
reuse that journal for canonical Wire request fingerprints and
canonical, request-correlated response frames.

## Stable key and canonical proof

The caller supplies a stable, authenticated
`ActorKey { durable_id, incarnation }` and its own private
`Arc<DurableInbox>`. **Do not use the process-local ActorId slot or
generation as the durable actor identity**: both can be reused after
restarts. Incarnation must change when durable Actor ownership or
identity changes.

The request key is `RequestKey { actor, request_id: u128 }`.
`request_id == 0`, zero stable Actor identity and zero CodeImage
release ID are rejected. A SHA-256 fingerprint covers the canonical
encoded WireEnvelope, including Actor type, client schema, Handler,
request ID and argument values. The replay entry also binds the
prepared signed CodeImage release ID.

The journal stores canonical `Value::Record` metadata, not an
untrusted C pointer, native frame or OS handle. Response bytes are
stored inside a canonical `Value::Bytes` envelope and checked
against the original request identity before replay.

## Crash-safe protocol

```text
authenticated Actor identity + signed release + typed WireEnvelope
    |
    v
DurableWireGate::admit(release_id, &wire)
    | New / Prepared: issue PreparedWireIntent
    | Uncertain: DO NOT REPLAY
    | Committed(bytes): send SAME authenticated response bytes
    v
PreparedWireIntent::mark_dispatched()
    |
    | persist IntentLogged + fsync BEFORE Actor mailbox admission
    | this is the irreversible replay fence
    v
Host sender / ActorRoutePump mailbox admission + native Effect
    |
    | side effects may be externally non-transactional
    | on failure, absence of a known authoritative result => Uncertain
    v
DispatchedWireIntent::complete(&WireResponse)
    |
    | checks Actor identity + request ID + Handler ID + client schema
    | persists canonical encoded reply + fsync
    v
send response bytes to authenticated client
```

Prepared and DispatchedWireIntent objects contain a clone of the
original `Arc<DurableInbox>`, so they cannot accidentally update
a different journal on replay or release completion.

The result of `admit` must be honored strictly:

- `New`: a new journal entry was fsync-backed.
- `Prepared`: entry was already prepared, but no dispatch intent
  exists. Caller may safely proceed to `mark_dispatched()`.
- `Uncertain`: an Effect or Actor operation **MAY** have executed.
  No automatic rerun. Inspect `pending_reconciliation()`, query the
  authoritative external system, then use an explicit reconciliation
  procedure before retry.
- `Committed(bytes)`: response was durably stored. Return these
  exact bytes; do not run the original Actor or Effect again.

The durable gate does **not** automatically enqueue Actor messages.
That integration must be ordered with Host admission; marking the
intent BEFORE enqueue may conservatively create Uncertain even if
the mailbox turns out full. This is safe (no duplicated Effects) but
requires a reconciliation or manually classifying no-dispatch errors.
Never optimistically move `mark_dispatched` after the Actor send
without a transactional operation claiming protocol.

## Limits and boundaries

- A committed WireResponse does not prove the external database,
  payment provider or remote API committed atomically with the
  journal. Providers need independent idempotency and reconciliation.
- This is not client authentication, authorization or anti-replay
  protection. SHA-256 is an integrity/fingerprint mechanism, and a
  private journal + verified release do not authenticate network
  peers.
- The journal is bounded to 64 MiB and individual frames to 1 MiB.
  Future compaction/rotation and externally anchored rollback floors
  are required for long-running services. Never truncate an active
  journal without a safe hand-off/reconciliation protocol.
- Stable Actor ownership and one exclusive journal writer are
  required. Distributed migration requires lease/fencing epochs and
  shared consensus or equivalent durable coordination.
- When a request body approaches the limit, its canonical
  journal frame or response envelope may exceed the journal's
  payload limit; reject it rather than silently omitting a
  durable record.
- No automatic network sending or Host ActorRoutePump dispatch is
  implied by constructing a gate or a prepared intent.
- Rust build, tests, fsync fault injection, cross-process restart,
  Actor state reconciliation and performance benchmarks are not yet
  executed.

Code: `crates/ucell-release/src/durable_wire_gate.rs`,
`crates/ucell-inbox/src/lib.rs`,
`crates/ucell-wire/src/response.rs`.

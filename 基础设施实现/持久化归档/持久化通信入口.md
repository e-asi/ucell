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

## Optional bounded DurableActorRoutePump

`DurableActorRoutePump` is an opt-in integration of the already
bounded `ActorRoutePump` and `DurableWireGate`. The Host provides
its authenticated stable `ActorKey`, private `DurableInbox`,
signed `ReleaseManager`, Actor, Effect worker handle and TimerService.

```rust
let gate = DurableWireGate::new(
    std::sync::Arc::new(DurableInbox::open(&journal_path)?),
    ActorKey { durable_id: stable_actor_id, incarnation: epoch },
)?;
let sender = releases.bind_actor(&actor);
let mut pump = DurableActorRoutePump::new(
    sender, gate, &runtime, effect_pool.handle(), timers.clone(),
    |request, reply_port| {
        // Authenticated, bounded Host Effect adapter.
    },
    256, Duration::from_secs(5), 16, 8,
)?;
match pump.send_packet(packet)? {
    DurableIngress::Admitted => {
        // Drive poll(max_steps) in the Host event loop.
    }
    DurableIngress::Replay(original_response) => {
        // Send EXACT durable response bytes; do not re-execute.
    }
    DurableIngress::Uncertain => {
        // Do NOT execute; reconcile with the provider.
    }
}
for outcome in pump.poll(64) {
    match outcome {
        DurableResult::Replied { request_id, packet } => {
            // Journal fsync has completed; send packet to client.
        }
        DurableResult::Uncertain { request_id } => {
            // No automatic retry, including after an Effect error.
        }
    }
}
```

Capacity checks happen BEFORE journaling; a saturated pump returns
`DurableIngressError::Full` with the original envelope or bytes,
and is therefore safe to retry when capacity becomes available.
Before any fsync, the wrapper also verifies the Actor's original
CodeImage is in the signed PREPARED release set with matching
type/schema, then uses WireRegistry to validate and adapt the
actual client schema and Handler arguments. Malformed, unregistered,
or incompatible network frames return `DurableIngressError::Wire`
(or `Preflight` for missing prepared releases) without creating
a durable intent.

For an otherwise admissible new request, the pump fsyncs
`IntentLogged` BEFORE posting it to the Actor mailbox. If mailbox
admission then fails, it returns `DispatchUncertain` and retains
the durable uncertain state for later reconciliation. This may
conservatively fence a request that never reached the Actor.
The operation MUST NOT be automatically repeated.

A known successful Actor result is converted to `WireResponse`
and written to the original journal BEFORE the pump exposes its
response packet. Any failed execution or failed journal completion
becomes `DurableResult::Uncertain`; external Effect failures may
have partially executed and must not be committed as proof that
nothing happened.

This integration is **not** a multi-resource transaction between
the durable journal, Actor state and outside databases. Long-lived
servers need bounded log rotation, safe recovery processing, and
provider-level idempotency. `DurableActorRoutePump` does not spawn a
background progress worker and does not modify legacy ActorRef::send.

## Read-only retry lookup and authoritative reconciliation

`DurableWireGate::lookup_existing(&wire)` checks the complete canonical
Wire fingerprint AND the saved typed request frame without changing the
journal. It reports `Prepared`, `Uncertain`, or `Committed` plus
the original release identity. In `Committed`, it verifies the stored
response's Actor type, Handler ID, client schema and exact u128 request
ID before returning the original encoded bytes.

`DurableActorRoutePump::send_wire/send_packet` now consult this
read-only lookup BEFORE checking execution-queue capacity and BEFORE
examining the Actor's *current* signed CodeImage. This matters after a
hot migration: a legitimate older request can replay its already
persisted response even when that native code is no longer loaded.
`Uncertain` remains blocked from reexecution even when the old image
has been unloaded. Conflicting bodies reusing a request ID are
rejected. Unknown and merely `Prepared` requests still require free
Actor capacity, a valid current StateTicket, signed PREPARED CodeImage,
WireRegistry schema validation, and the normal fsync-before-dispatch
protocol. No new journal entry is written by a saturated admission.

An `IntentLogged` request may be resolved explicitly with
`DurableWireGate::reconcile_with`, or with the bounded pump's
`reconcile_with` forwarding method. The latter also rejects a request
whose execution remains in-flight in that pump.

```rust
// The Host has ALREADY authenticated the ActorKey and stopped any
// outstanding invocation for request.request_id.
// Ask the authoritative provider using its ORIGINAL idempotency key.
// evidence and the verifier are supplied by the application, NEVER
// deduced from a timeout, socket close or lack of a reply.
let committed_packet = pump.reconcile_with(
    &request,
    &confirmed_success_response, // status MUST be Ok
    &provider_receipt_bytes,
    |ctx, receipt, response| {
        // Verify provider signatures/transaction IDs, and bind the
        // provider result to ctx.key, ctx.request_fingerprint,
        // ctx.release_id, ctx.original_frame and response.
        provider.verify_original_effect(ctx, receipt, response)
    },
)?;
```

Only a positive verified `ResponseStatus::Ok` is accepted.
A mismatch, failed verifier, still-active request, non-IntentLogged
phase or mismatched response identity does not change journal state.
A verified response passes through the existing `complete()`
`fsync` barrier before any packet is returned. When application
semantics cannot provide conclusive evidence, leave the request
`Uncertain` and report it for human or provider reconciliation.

**Security boundary:** `reconcile_with` does not validate provider
credentials by itself. A permissive verifier callback would invalidate
the safety claim. The caller must authenticate the provider and bind
its proof to the same durable Actor identity and original idempotency
key. Journal hash chaining is tamper-evidence against accidental
corruption, not a MAC or filesystem rollback defense. A trusted
external sequence floor and secure journal storage remain required.

Operator recovery should use
`DurableActorRoutePump::pending_reconciliation_page(after_request_id, limit)`
(or the equivalent method on `DurableWireGate`) instead of gathering
all pending entries. It returns original `ReconciliationContext`
values sorted by the exclusive `request_id` cursor and restricted to
the gate's stable ActorKey. A page holds at most 512 results, so
memory scales with the page, although scanning the current in-memory
journal index is still O(total entries) per page. Concurrent writes
mean this is an operational cursor, not a snapshot-isolated transaction.

This stage adds source fixtures for the replay/uncertain lookup,
saturated execution admission, malformed/conflicting request rejection
and verified reconciliation after a journal reopen. The fixtures were
not compiled or executed, per the source-first development policy.

## Canonical TCP response writer and client decoder

The existing `ucell-net::wire_routed::WireReplyPort` now has
`send_canonical_packet(packet)` for the *exact* `UCELRESP` bytes
returned by `DurableResult::Replied` or `DurableIngress::Replay`.
It decodes and verifies the response, then checks the original Actor
type, Handler ID, client schema and 128-bit request ID against the
same-connection reply capability. A mismatch or corrupt frame is
rejected **before** taking an outbound queue slot. Successfully
validated bytes are prefixed with the existing 4-byte little-endian
TCP frame length and enqueued via `ReadHandle::send`, reusing bounded
per-socket and global outbound budgets. A cloned reply capability
admits at most one successful send; failures before admission may
retry the same packet.

The new `ucell-net::wire_canonical_replies::CanonicalReplyDecoder`
incrementally decodes the framed UCELRESP stream, validates payload
and checksum, keeps only one incomplete frame, and poisons the
connection on corrupt framing instead of attempting unsafe byte
resynchronization. The older UCELRPLY protocol and decoder remain
separate for compatibility.

For example, from a Host-controlled event loop with a retained
`RoutedWire::reply_port` belonging to the original connection:

```rust
let receipt = original_reply_port.send_canonical_packet(committed_packet)?;
 // Receipt means the nonblocking writer accepted the bytes.
 // Peer delivery is NOT confirmed until the application/transport
 // has its own acknowledgement contract.
```

The source-level reply-port writer is **not yet automatically wired**
to `ActorWireServer` + `DurableActorRoutePump` lifecycle; an
application must retain and correlate reply capabilities, drive
`poll()` and report network failures. TLS, client authentication,
disconnect ownership, retry policy and end-to-end Host integration
remain open. Neither socket write completion nor retry implies
external Effect exactly-once execution.

## Optional Host-owned TCP durable reply bridge

`DurableTcpBridge` in `ucell-release` now connects a
`DurableActorRoutePump` to a `RoutedWire` with the original
same-connection `WireReplyPort`, without making the port visible to
Guest code or executing network sends inside an Actor handler.

- `admit(routed_wire)` performs the existing durable admission.
  `Admitted` stores ONE bounded reply capability for the request.
  `Replay` immediately queues the original committed UCELRESP bytes.
  `Uncertain` never reexecutes the Actor or Effect.
- `poll(max_steps)` advances at most the route pump's bounded per-turn
  work and sends only fsync-committed responses on the original socket.
  Unknown/lost reply capability is reported as `Uncertain`, not as
  a claim of remote delivery.
- A `TcpWrite::Queued(receipt)` means the Mio outbound reactor
  accepted the write command; it does not mean peer delivery.
  A `TcpWrite::Retry { packet, port, reason }` returns the original
  canonical bytes and one-shot reply capability after a failed queue
  admission. The Host may retry the SAME transport write without
  rerunning the Actor. Do not conflate a network retry with reexecution
  of the external side effect.
- `pending_reconciliation_page` and `reconcile_with` remain available,
  and the bridge refuses provider reconciliation while the matching
  request still owns an in-flight reply slot.

The bridge is **explicitly Host-driven**: an application must arrange
delivery of `RoutedWire` from `ActorWireServer::bind_routed`, invoke
`admit` and `poll` on a control loop, and retain/inspect write
receipts. Automatic server bootstrap, TLS/client identity binding,
connection teardown policy, flow control across the Actor callback
boundary and OS-target end-to-end acceptance remain unfinished.

## Host-owned real TCP lifecycle (new source milestone)

A complete optional control-loop facade now exists:

```rust
use ucell_net::wire_service::InboundLimits;
use ucell_release::{DurableTcpService,DurableTcpEvent};

// Runtime, signed ReleaseManager, stable ActorKey, DurableWireGate,
// EffectExecutor and DurableActorRoutePump have been initialized.
let mut service = DurableTcpService::bind(
    &runtime, "127.0.0.1:0",
    InboundLimits::default(),
    durable_actor_pump,
    128, 8 * 1024 * 1024, // Host queue slots and total owned bytes
)?;

loop {
    // Run on a Host control thread, NOT on an Actor scheduler worker.
    for event in service.poll(64, 128) {
        match event {
            DurableTcpEvent::Admission(admission) => {
                // Admitted / Replay / Uncertain; handle explicitly.
            }
            DurableTcpEvent::Completion(completion) => {
                // Inspect TCP write receipts; do NOT assume peer delivery.
            }
            DurableTcpEvent::Rejected(rejected) => {
                // Examine the original connection, request and reason.
                // A dispatch-uncertain failure MUST NOT auto-reexecute.
            }
        }
    }
    // The application integrates this polling with its own
    // event loop/timer and shutdown signal. Do not busy-spin here:
    // use an event-loop notification or bounded Host sleep/wakeup.
}
```

`ActorWireServer::bind_routed_inbox` starts the existing Mio listener
only after a bounded Host `RoutedWireInbox` and the shared
`WireRetryDriver` are published. Each accepted message carries
a same-connection reply capability. Its canonical frame length is
measured ONCE during validated decoding, and reused for ingress and
Host queue byte budgets; no extra large-payload serialization occurs
on every capacity retry.

The service exposes `DurableTcpStats` via `stats()` to monitor
admission, replay, uncertain results, rejection, Full retry attempts,
durable completion and outbound queue rejection. These are
cumulative Host control-loop counters, not client-delivery metrics.

The Host FIFO has independent message and byte limits. When full,
`WireIngress` preserves the original envelope in the per-connection
queue and withholds read credit, then resumes via the coalesced retry
notification on Host pop. An individually oversized request is
rejected/closed instead of remaining perpetually blocked. A shared
`DurableTcpService` can hold at most one additional pre-dispatch
request if the underlying durable execution pump is full; it retries
that exact request before consuming newer Host FIFO entries.

`poll(max_completions, max_admissions)` processes already finished
durable calls first (making room), then admits bounded new work.
It emits explicit `Rejected`, `Uncertain`, `Replay`, `Admitted`
and `Replied` outcomes instead of silently rerunning Effects or
discarding a failed response write. Its `shutdown()` tears down
network ingress and closes the Host FIFO. Already dispatched Effects
remain under the durable uncertain/reconciliation contract.

This milestone adds unexecuted source fixtures for real loopback
TCP two-request FIFO backpressure, shutdown, canonical split/coalesced
frames, and a full Host loopback request -> fsync commit -> UCELRESP
write -> second-connection exact replay with a single Guest invocation.

**Not production-ready:** no runtime test has been executed, and there
is no TLS/mTLS, authenticated remote ActorKey mapping, transport ACK,
connection-principal authorization, host scheduling integration with
a real production daemon, journal compaction, or multi-node fencing.


### Fsync poisoning is terminal for replay admission

A journal write/sync failure poisons that `DurableInbox` instance.
`DurableWireGate::lookup_existing` and explicit
`reconcile_with` now call `DurableInbox::checked_find`, which
refuses to return any cached committed result while poisoned.
The older `find` method is inspection-only; never use it to
authorize new Effects or retransmit an allegedly durable response.
An operator must repair/reopen a valid journal under the existing
exclusive lock and externally anchored antirollback floor.
A partially written tail is not automatically truncated.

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
- Constructing a bare gate alone does not enqueue an Actor message.
  The optional DurableActorRoutePump explicitly integrates it
  with the bounded Host sender; external network reply transmission
  remains the caller's responsibility.
- Rust build, tests, fsync fault injection, multi-process recovery,
  Actor state reconciliation and performance benchmarks are not yet
  executed.

Code: `crates/ucell-release/src/durable_wire_gate.rs`,
`crates/ucell-inbox/src/lib.rs`,
`crates/ucell-wire/src/response.rs`.

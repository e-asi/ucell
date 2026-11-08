# Unified signed Actor sender: synchronous + asynchronous + Wire

**Branch:** `feature/runtime-s0`  
**Status:** committed Rust source and regression fixtures; NOT compiled, tested or measured.

## Host ingress API

A normal `VersionedActorRef::send(Value)` still means the existing
legacy synchronous GuestV1 mailbox operation. Its signature cannot
carry a native async continuation result or start/commit receipt. It
would be dangerous to silently spawn a native async task and then
drop the only owner of its session and cancellation state.

The Host now obtains an explicit, lightweight sender facade:

```rust
let sender = releases.bind_actor(&actor);
match sender.send(canonical_message)? {
    RoutedActorMessage::Synchronous(receipt) => {
        // Host event loop polls receipt.try_result().
    }
    RoutedActorMessage::Asynchronous(mut pending) => {
        // Host event loop polls pending.try_start_offloaded_timed(...).
        // Own the returned AsyncSession through terminal completion.
    }
}
```

`RoutedActorRef::send` AUTOMATICALLY determines sync versus async
from the cryptographically verified, prepared Actor CodeImage's
metadata (the `MessageCatalog` and `AsyncActorDirectory`). The
application does NOT need to decide based on method names or
untrusted flags. Both routes enter the same bounded Actor mailbox.

The returned `RoutedActorMessage` is deliberately explicit and
must be owned by the Host. Enqueue success is NOT execution or
external-effect success. The API is nonblocking and does not create
a background thread, bypass mailbox admission or silently retry
effects after ambiguous timeouts.

## Wire/transport ingress

`RoutedActorRef::send_wire(WireEnvelope)` additionally:

1. Captures the Actor's exact CodeImage/type/schema ticket.
2. Uses the registered, versioned `WireRegistry` to validate and
   adapt the client argument record into canonical Handler message
   fields; it refuses unsupported schema downgrades.
3. Re-checks the Actor's release ID after adaptation. A concurrent
   migration is a version-fence error, never a silent reroute under
   the new release.
4. Dispatches through the exact same `send` path and preserves
   the original 128-bit `request_id`, `handler_id` and client schema
   version in `RoutedWireMessage`.

`send_packet(Vec<u8>)` adds canonical frame parsing and checksum
verification for TCP/WebSocket/HTTP ingress. On wire corruption,
unsupported schema, actor-version race or mailbox admission
failure, `WirePacketReject` returns the EXACT ORIGINAL byte vector,
without re-encoding or losing the request correlation ID.
`WireRouteReject` similarly returns the original WireEnvelope.
This allows backpressure/retry at the transport edge.

The wire checksum is NOT a cryptographic message signature or user
authentication. Network ingress must still enforce authenticated
actor ownership, ACLs, anti-replay, frame-size limits, rate limits
and transport security.

## Important execution guarantees

- **Sync:** `submit_release_bound` executes only if the actual
  mailbox turn still has the signed release that selected its
  Handler. A migration is `GuestError::Version`; it never
  invokes an unfamiliar handler under another version.
- **Async:** the mailbox-ordered snapshot turn captures the Actor
  state AFTER all preceding messages. It checks the release
  selected for the signed routing directory, consumes one bounded
  native instance quota, and starts a version-pinned GuestAsyncV1.
- **await result:** `AsyncCommitSession` can map a native result to
  a candidate state and commit with the ORIGINAL StateTicket
  using the Actor mailbox CAS, rejecting stale revisions.
- **lifetime:** parent Actor exit links cancel its continuations;
  completed tasks release those links and tracked deadlines.
  Independent Callback pins protect old native worker closures.

## Current restrictions and planned integration

- `RoutedActorRef` is a Host-level facade, not an in-place change
  to `VersionedActorRef::send`; old clients must opt into it.
- The caller still operates an event loop or Host scheduler to
  advance PendingAsyncRoute and own AsyncSession. No automatic
  endpoint-to-reply transport forwarding is implemented.
- Async Effect callback policy, deadlines and quotas are explicitly
  chosen through the offloaded/timed start methods; raw start
  methods remain available for trusted integrations.
- The WireRegistry requires canonical signed MessageCatalog
  registration for target releases; unsigned `send_packet`
  bytes are never authorization to run code.
- Thread/OS I/O cancellation, dynamic release retirement, durable
  response deduplication, compiler-generated post-await state
  mutation, ABI correctness and native end-to-end tests remain open.

No Rust compiler, test runner, CI, sanitizer, native DSO hot swap or
QPS benchmark has been executed in this source-first iteration.

## Bounded, explicit event-loop pump

The new `ActorRoutePump` owns a bounded set of in-flight signed
wire requests and advances every state with a nonblocking
`poll(max_steps)` round-robin pass. It is an ordinary Host-owned
object, **not** an implicit background thread and does not create
unbounded queues.

```rust
let sender = releases.bind_actor(&actor);
let mut pump = ActorRoutePump::new(
    sender, &runtime, executor.handle(), timers.clone(),
    |await_request, reply_port| {
        // Trusted Host implementation of the external Effect.
        // This callback runs in the bounded Effect executor.
    },
    128, std::time::Duration::from_secs(5), 16, 8,
)?;

pump.send_packet(network_frame)?;
for completed in pump.poll(64) {
    // completed.request_id and client_schema_version correspond
    // to the ORIGINAL versioned WireEnvelope at ingress.
    // Encode the response for the correct client or map error.
}
```

`send_wire(WireEnvelope)` and `send_packet(Vec<u8>)` perform
signed version-fenced routing before adding an in-flight slot.
A full pump rejects new work BEFORE mailbox admission and returns
the complete original envelope or bytes. `poll` visits at most
the requested number of items; awaiting one external request does
not hold up other entries. Sync results arrive as canonical Values.
Async results are decoded from canonical GuestAsyncV1 bytes.
Errors are tagged as synchronous mailbox errors, native-start
failures, native completion errors or canonical decode failures.

The pump owns started sessions through terminal completion; its
Drop invokes the signed session's best-effort cancellation behavior.
The Host must drive `poll` as part of its normal event loop and
provide an Effect executor with real external I/O deadlines.
This is a SOURCE-ONLY adapter, not verified production routing.

### Remaining response integration

`RouteCompletion` preserves request ID, method ID and the original
client schema version, but it does not yet automatically encode an
HTTP/WebSocket/TCP reply, authenticate the network peer or
durably replay/reconcile external side effects. A transport adapter
must manage those separately before acknowledging clients.

## Canonical response packets and optional durable replay

`ucell-wire/src/response.rs` now defines a separate `UCELRESP`
format for response frames (not reinterpretable as `UCELWIRE`
requests). The versioned frame contains Actor type ID, Handler ID,
client schema version, original 128-bit request ID, stable public
response status and canonical result Value. SHA-256 verifies accidental
corruption; it does NOT authenticate clients.

`ActorRoutePump::poll_frames(max_steps)` converts synchronous and
asynchronous completions to bounded, checksum-validated response
frames. Private Host error messages do not appear on the wire.
Results that exceed the 1 MiB frame boundary are replaced with a
small `Internal` response retaining the original request identity.

A per-pump in-flight `request_id` set rejects accidental client
retries before mailbox admission, and releases the key after terminal
completion. This in-memory set is **not** crash-safe replay
protection.

For a durable option, `DurableWireGate` wraps the existing
fsync-backed `DurableInbox`; `DurableActorRoutePump` integrates the
same journal with bounded Host Actor routing. Only an authoritative
successful completion and its fsync-backed response record are
replayed. An unknown external-effect outcome remains
`Uncertain` until independent provider reconciliation.
See `docs/durable-wire-ingress.md`.

Transport adapters must still authenticate the client, identify its
stable Actor, apply ACLs/rate limits, handle partial socket writes and
choose explicit delivery and retry policies. No claim of
end-to-end exactly-once network or database execution is made.

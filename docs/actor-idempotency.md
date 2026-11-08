# Bounded Actor-local request idempotency window

ucell-app now maintains a replay window in each Actor ProgramCell, protected
by the SAME exclusive lock as message execution and state migration.

For versioned WireEnvelope messages with a nonzero request_id:
- The Host hashes the complete canonical request.
- An already-completed matching ID returns its cached response.
- Reusing an ID with different request bytes returns ReplayConflict.
- The window survives in-place V1 -> V2 Actor state and code migrations.
- Maximum 1024 request IDs and 4 MiB cached response bytes per Actor.
- Replies larger than 128 KiB are recorded as tombstones; duplicates get
  ReplayResultUnavailable rather than replaying the side effect.
- Errors and native panics do not commit state and are not remembered as
  successful requests.

request_id==0 indicates fire-and-forget and does not request deduplication.

The window is finite and not durable. Old IDs evicted by capacity can execute
again, and an Actor restart or another node loses this in-memory history.
This is NOT globally exactly-once, exactly-once delivery, authorization, or
a replacement for application idempotency/durable transaction logs. A future
storage/consensus-backed inbox must provide durable idempotency across restarts.
Current source remains unbuilt/untested per explicit development workflow.

# Random session-scoped Wire RPC request IDs

The Actor replay cache uses request_id as an idempotency key.
Previously every new outbound WireClient began at request_id=1,
causing unrelated clients to collide with each other at the same
hot-upgradable Actor even when their payloads were different.

WireCallBook::new now obtains an OS CSPRNG 64-bit connection namespace
using getrandom 0.3 and allocates monotonically increasing 64-bit
per-book sequence numbers. The wire-visible u128 request ID is
namespace << 64 | sequence. The sequence never wraps; exhaustion
fails explicitly. Every new client book obtains a new namespace.

with_namespace exists for deterministic tests and deliberately
managed trusted recovery only; reusing a namespace across clients
is unsafe. A random 64-bit namespace has a finite birthday collision
probability and is NOT a cryptographic peer identity or durable,
cluster-unique request ID. Authenticated node/session epochs and
durable allocation remain required for distributed exactly-once
semantics. No tests have been executed.

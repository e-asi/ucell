# Replay cache preserves original execution schema

A hot-upgradable Actor can commit request R under schema V1, migrate
to V2, then receive a replay of the same request ID. Its bounded
ReplayWindow previously returned only Value. Newly added schema
metadata would then incorrectly tag this V1 result as V2 based on
the CURRENT program, causing a spurious V2->V1 migration.

Each CachedReply now stores the ORIGINAL execution_schema alongside
the canonical request fingerprint and response. Replay lookup returns
the original (schema, Value) pair. The initial commit writes it under
the same state/migration mutex as the business effect, and the
versioned response adapter uses that stored version for duplicates.

A replay with the same ID and different bytes remains ReplayConflict.
Oversized-response tombstones still cannot be replayed. This cache
is process-local and does NOT survive crash/restart or guarantee
exactly-once external side effects. Source-only tests, not executed.

# Source end-to-end: TCP RPC survives live Actor V1-to-V2 migration

A real localhost WireClient connects to one ActorWireServer configured
with bind_versioned_routed and submits a version-1 canonical request.
The destination Actor commits a counter update and returns a typed
UCELRPLY result to the same client TCP socket.

While that connection remains open, the versioned Actor's state
schema migrates additively from V1 to V2. The same old client submits
another V1 Wire message with a new request ID. WireRegistry adapts
its request to the actual V2 execution schema under the Actor state
migration mutex. The expected counter results are 7, then 14, with
V2's new default field preserved in the Actor snapshot.

The reply echoes the client's V1 wire schema version, not the Actor's
internal V2 state version. This is valid for the example's stable
i64 response Value; richer response types require explicit response
schema adapters before production.

This acceptance test is SOURCE ONLY and has not been compiled or run.

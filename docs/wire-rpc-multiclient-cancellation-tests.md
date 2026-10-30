# Source regressions: cross-client replay isolation and RPC cancellation

The live Actor V1-to-V2 migration network acceptance scenario now
uses TWO independently connected WireClient instances. The first
client invokes the Actor across migration (counter 7 -> 14), and a
second client calls the same Actor after migration (counter 21).
The test asserts the random request ID namespace differs across
those client connections, avoiding stale Actor replay cache conflicts.

A separate client test cancels a still-pending RPC using
ClientHandle::cancel, checks the waiting receipt resolves Cancelled,
rejects a repeated cancel, keeps the socket worker alive and ensures
the pending call table is empty. Cancellation remains best effort:
if the frame was already transmitted, remote Actor execution may occur.

All tests are source-only; they have not been executed.

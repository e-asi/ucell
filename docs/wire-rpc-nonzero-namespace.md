# Reject the legacy zero RPC namespace

Production WireCallBook::new now rejects the all-zero OS-random
64-bit session namespace, retrying entropy acquisition at most four
times. A zero prefix would recreate legacy request IDs 1,2,...
even though another client could already have used those values
in an Actor's replay window.

WireCallBook::with_namespace remains a deterministic/testing interface
and may explicitly choose zero for test fixtures. It must never be
used with a reused namespace in an untrusted multi-client deployment.
Source-level change; tests are not run.

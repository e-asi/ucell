# Client-side Actor Wire call correlation

WireCallBook tracks a bounded set of client-side outstanding requests.
A register() call allocates a strictly increasing, never-reused u128
request ID, records the expected Actor type and Schema version plus
a monotonic deadline, and returns a CallReceipt.

When a UCELRPLY message arrives, complete() verifies request_id,
actor_type_id and schema_version. Mismatched/unknown/duplicate replies
cannot consume a valid pending call slot. Successful replies are
delivered through a bounded one-element completion channel. Expired
requests are removed by a shared timer driver calling expire(now);
there is no OS thread per call. cancel() handles failed sends and
close() drains outstanding receipts on shutdown.

This provides process-local request correlation and bounded waiting,
not authentication, exactly-once execution, crash durability or
network retransmission. Even cryptographically checksummed messages
require TLS and peer identity to prevent an attacker forging replies.

Source-only tests written; no compilation or run executed.

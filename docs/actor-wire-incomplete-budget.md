# Global budget for partial TCP Wire decoder frames

In addition to the exact byte budget for fully decoded messages queued
for Actor delivery, WireIngress now tracks incomplete frame bytes
across all live per-connection WireDecoder instances.

The default incomplete-frame budget is 16 MiB per ingress, configurable
via with_incomplete_limit or InboundLimits.max_incomplete_bytes_total.
After each bounded ReadEvent chunk, the new parser-buffer size is
charged against the aggregate BEFORE the connection is granted a new
read credit. Exceeding the limit closes the offending connection.

All decoder reservations are released on successful message completion,
malformed packet, explicit close and normal EOF. An invalid parser
cannot keep a phantom reservation after its session has been removed.

This is a memory-limit policy, not a slowloris timeout or admission
fairness guarantee. Per-client read deadlines, kernel socket buffer
limits and authenticated transport still require further development.
No code has been compiled or tested.

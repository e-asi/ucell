# Per-service bounded ingress telemetry

WireIngress::stats() and ActorWireServer::ingress_stats() now expose
a consistent snapshot of:
- active TCP connection sessions;
- deferred Close requests;
- decoded frames waiting for Actor mailbox admission;
- aggregate decoded frame bytes held in the ingress;
- aggregate incomplete Wire decoder frame bytes;
- configured aggregate decoded/incomplete budget ceilings.

The Host can poll these values from an operator thread for capacity
planning and overload signals. Unlike a raw per-Actor map iteration,
each snapshot is taken under the same short ingress lock that updates
the resource counters.

RetryStats separately tracks attempts, blocked cycles and errors.
These values are observability and admission evidence, NOT a benchmark
or proof of distributed exactly-once delivery. No runtime tests run.

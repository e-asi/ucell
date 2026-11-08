# Byte budgets for decoded Actor Wire queues

WireIngress now accounts exact canonical encoded Wire message bytes,
not only FIFO message count. Defaults: 2 MiB pending per TCP connection
and 32 MiB pending across an ingress; with_memory_limits allows
stricter thresholds before accepting connections. An oversized
admission fails closed by closing the affected socket and releasing
its retained session state.

Each queued message carries a charged size. Successful Actor mailbox
admission releases that charge; Full-mailbox retry preserves the same
owned payload and its charge. Removing a connection releases the whole
remaining charge, including protocol-error and closed-target paths.

These limits exclude ONE in-progress incremental decoder frame of
up to 1 MiB per active connection. A global incomplete-frame reservation
policy is still needed for a truly resource-bounded untrusted listener.
Source-only tests have not executed.

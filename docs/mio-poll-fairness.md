# Kernel readiness fairness under virtual backlog

Both Mio event loops previously used an unconditional continue when a
bounded accept/command batch was exhausted or when a connection had
known virtual readiness. This could cause the reactor to *never call*
Poll again during an endless stream of new work. The finite batch
limit alone did NOT protect existing sockets from starvation.

The loops now ALWAYS return to the OS poll boundary. If internal
work remains (queued commands, unfinished accept backlog, known socket
read/write readiness), Poll uses timeout=ZERO and refreshes kernel
events without blocking. Otherwise the loop uses a bounded maintenance
timeout or waits for a genuine OS/waker event.

This is essential for the outbound RPC client: a producer could
otherwise keep command_backlog true and indefinitely prevent initial
TCP connect notification, reply reads and EOF processing. The change
corrects logic, not a benchmarked throughput result.

Source-only implementation; no runtime tests executed.

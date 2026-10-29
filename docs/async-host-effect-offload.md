# Actor external effect offload via bounded worker pool

ucell-async-host now has optional offloaded spawns:

- spawn_pinned_offloaded
- spawn_native_pinned_offloaded
- spawn_durable_pinned_offloaded

The Actor turn serializes state transition to Waiting and optionally
fsyncs the canonical frame and dispatch Intent. It then calls a nonblocking
EffectHandle::try_submit. A full/closed bounded queue returns a terminal
Host error instead of running external callbacks on an Actor worker.
Accepted tasks run on a fixed-size worker pool, with their own panic
isolation and cancellation signal to the waiting Actor.

These methods protect the original signed native CodeImage until its Actor
continuation terminates; an effect callback must not retain bare guest
pointers after the ABI call. Durable admission remains conservatively
IntentLogged even if queue admission fails, pending reconciliation.
For true high-throughput TCP, an OS async completion driver is preferred;
the worker pool targets transitional blocking libraries only.

Existing spawn functions retain their original inline-effect behavior for
compatibility. The new interfaces have not been compiled or tested yet.

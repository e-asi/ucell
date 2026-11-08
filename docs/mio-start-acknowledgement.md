# Acknowledged Mio listener activation

ReadHandle::start_accepting_confirmed returns a StartReceipt. The Reactor
sends its acknowledgement only AFTER the kernel event registry has
successfully registered listener READABLE interest. A failed registry
call is returned to the caller and stops the worker.

ActorWireServer uses this receipt and returns from bind only after
confirmed activation, with a finite Host-side timeout. This tightens
the existing start-paused two-phase publication protocol: routes and
retry handles are published first; the OS listener registration is
confirmed second; only then does bind report a ready service.

The previous fire-and-forget start_accepting remains available for
low-level callers. Never wait for the receipt from an Actor scheduler
worker. Source-only regression exists, not executed.

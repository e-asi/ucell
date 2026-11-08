# Native CodeImage lifetime while an external effect is offloaded

An Actor's own continuation CodeImage pin is NOT enough to protect an
independent queued/active effect callback: cancellation can destroy the
Actor before a callback finishes on another executor thread.

The async Host now clones its classified ImagePin (when present) and an
owned Arc<CodeImage> into every offloaded effect job. The task retains both
until the effect callback returns or panics and its closure capture has been
destroyed. Consequently, cancelling the Actor cannot prematurely unload
a DLL/SO while a worker still uses a native callback.

For inline execution and session termination, the Host explicitly
destroys guest continuation state and callback captures while the original
residency pin remains alive. The guard is released only afterward.
Pending jobs that are rejected by queue admission are destroyed while
the Actor still retains the original pin.

All native references must use registered classified pins: this does NOT
make untracked raw pointers safe, and it is not a substitute for OS I/O
completion fencing or sanitizer-backed conformance. No tests have run.

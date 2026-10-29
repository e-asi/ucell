# Blocking external effects: bounded scheduler isolation

The new ucell-effects-executor crate owns a finite worker pool and bounded
mpsc queue. Actor scheduler code can submit a closure through try_submit;
when the queue is full, it immediately fails with Full, not block the Actor
scheduler. Worker panics are isolated and counted; closure capture drop glue
is run by the worker while any explicit CodeImage pin stays owned by the
closure/continuation.

The pool is for transitional blocking APIs. Future IOCP/epoll and async
drivers should provide native nonblocking completion instead of one thread
per socket. In particular, the pool never creates a thread per await.

Shutdown closes admissions, drains accepted operations and joins workers.
It cannot forcibly kill a blocking external library call. Caller-provided
timeouts/cancellation, CodeImage residency, and external idempotency remain
required.

Code exists as source; validation and benchmarks have not run.

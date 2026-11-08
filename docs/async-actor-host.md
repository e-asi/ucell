# Actor-scheduled stackless async host (experimental)

ucell-async-host integrates the restricted ucell-async-vm continuation
interpreter with the real M:N ucell-runtime scheduler and bounded mailboxes.

Each async invocation has its own Actor mailbox and ucell-coro::Frame:
- Begin executes until a budget-bound yield, await, failure, or completion.
- Yield requeues Continue as another turn, rather than blocking a worker.
- Waiting drains its await-effect outbox and calls a NONBLOCKING provider
  with a ReplyPort. An inline reply only enqueues the event.
- Replies with incorrect request IDs are ignored by the Frame event guard.
- Timeout and Cancel terminate execution.
- Terminal results are delivered through an external receiver.
- Guest frame destructors run while their CodeImage guard remains alive.
- A Weak self-reference avoids handler/ActorRef ownership cycles.

Providers MUST NOT block the Actor worker: they must hand blocking I/O
or external RPC to an independent execution pool. Dropping a session
does not automatically cancel an already published external side effect.

This is source-level async VM integration, not a native GuestV1
continuation ABI or compiler-emitted LLVM state machine.
No intermediate build/test has been run.

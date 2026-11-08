# Actor exit monitoring and quiescent supervisor restart (source-only)

## Runtime one-shot exit signal

`ActorRef::watch_exit(SyncSender<ActorExit>)` registers an observer on
the Actor's bounded monitor list (up to 1024 observers per Actor).
The payload identifies the concrete `ActorId` and terminal
`StopReason`: `HandlerStopped`, `Panicked`, or `ExplicitClose`.
The registration and terminal state transition share the mailbox mutex,
so a late registration immediately receives the already-published
terminal status instead of missing a stop event.

Events are delivered via `try_send` **outside** the Actor mailbox lock.
This does not block a scheduler worker. A full/disconnected channel can
coalesce or discard a notification; the terminal status is retained in
Actor memory and is always queryable. Consumers must not assume that
every stop produces an individually enqueued message.

## The difference between CLOSED and QUIESCENT

`close()` immediately seals ingress, but a handler may remain on its
stack, and queued message destructors may release retained native
CodeImage pins or reenter the runtime. Those cleanup paths must not
run while holding the mailbox mutex.

The mailbox tracks:
- `running`: set atomically with dequeue, cleared with the handler
  outcome under the same mailbox mutex;
- `draining`: count of concurrent close/terminal message-drop paths,
  incremented *before* unlocking for destructor execution;
- `exit_published`: a one-way final state after both `!running` and
  `draining == 0` and terminal reason recorded.

`ActorRef::is_quiescent()` is true only after exit publication.
The final cleanup path drains watcher senders once, then emits a
single, nonblocking exit notification. External explicit close during
an executing handler defers publication until that handler and all
concurrent queued-message drains have finished. This is still
process-local: detached callbacks and separate I/O operations must
retain and fence their own CodeImage lifetimes.

## Supervisor host wait and restart barrier

`Supervisor` registers one Actor-exit observer for each child before
publishing its `SupervisedRef`. It owns one bounded channel with
capacity 1 for the entire supervision tree, independent of child count.
`wait_and_poll(timeout)` first processes already terminated children,
then waits on that channel and reevaluates child states.
No periodic sleep loop is required to detect a normal exit/panic.

After detecting a restartable child, `poll()` computes the affected
`OneForOne`, `OneForAll` or `RestForOne` group and eligibility
according to child restart policy. It checks the replacement count
against the sliding restart budget BEFORE closing siblings.
All affected old child ingress is then closed. The group is kept as a
pending batch until ALL affected old Actors are quiescent, preventing
replacement publication while an old sibling still runs a handler
or mailbox destructor.

Replacement registers its exit observer before the new address
becomes visible. A replacement error is terminal: the supervisor
closes every child ingress so a partially completed batch is not
misreported as a healthy supervision tree.

## Scope and verification

The APIs are Host-managed, not an independently scheduled supervisor
worker. `wait_and_poll` must not block an Actor scheduler thread.
A permanently blocking old handler can prevent a group from
restarting; safe force-kill or arbitrary thread cancellation are NOT
provided. No transactional rollback, distributed owner fencing,
detached effect revocation, or production CodeImage lifetime proof
is implied.

Source-only regression cases cover deferred notice during running
handlers and pending mailbox destructor drops, late registration,
bounded watcher capacity, panic exit, and a group restart blocked
until old handlers complete. No compilation or tests were executed
under the current development-only workflow.

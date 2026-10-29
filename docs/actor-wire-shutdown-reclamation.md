# Deterministic owned-frame reclamation on Wire service shutdown

ActorWireServer shutdown now performs a closed admission barrier
on its ReadEvent Actor, joins the Mio read thread, joins its ONE
retry worker, then clears all in-memory WireIngress connection
sessions and deferred socket controls. All decoded pending-message
byte counters and incomplete-frame counters are returned to zero.

The cleanup is idempotent. No application receives further events
from this service after the Reactor has stopped and its owned Actor
has closed. A handler already executing at close time is allowed to
finish before the final ingress mutex is acquired.

Only the network Host's own buffers and counters are discarded. Wire
messages already delivered into a separate destination Actor's mailbox
are NOT recalled, and external side effects are not undone.
Crash-consistent redelivery remains separate durable Inbox work.

Source tests added; not compiled or executed.

# Direct TCP Wire forwarding to hot-upgradable Actors

VersionedActorRef::try_send_wire now preserves the ORIGINAL WireEnvelope
in SendError::Full/Closed/RuntimeStopped. The earlier send_wire method
still provides its existing CallError API for callers that do not need
the original payload on rejection.

WireIngress::new_versioned(handle, VersionedActorRef, WireRegistry, ...)
forwards a fully decoded canonical message directly to a hot-upgradable
Actor. It uses the new nonblocking, payload-preserving admission method;
when the mailbox is full, the exact owned message returns to the bounded
FIFO and remains queued until retry(). No intermediary Actor is needed.

Message schema conversion still occurs only when the destination Actor's
turn starts, under the same state lock as migration. This avoids adapting
a message against a guessed version at network receive time.

Connection-level credits keep the network socket paused while the
downstream mailbox is full. Source tests were added for error payload
preservation but have not been executed.

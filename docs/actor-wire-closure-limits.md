# Fail-closed bounded deferred closes and independent session borrows

WireIngress no longer holds a mutable session reference while forwarding
a message to an Actor or while attempting to close the connection.
Each FIFO pop uses a short borrow, allowing a rejected frame or a
closed target Actor to safely discard the session before submitting
a reactor-control command. Full-mailbox errors still push the ORIGINAL
owned frame back to the front of the same bounded FIFO.

If the bounded reactor Close command queue cannot accept a Close,
WireIngress retains the connection ID for retry. The deferred-close
set is now itself capped at max_sessions, rather than being allowed
to grow indefinitely across a long series of rejected/removed sessions.
If the cap is exhausted, the network reactor is stopped and its pending
Close set is cleared: fail closed under repeated hostile traffic.

This is source code only; running Rust borrow checking and network
stress tests remains part of final acceptance.

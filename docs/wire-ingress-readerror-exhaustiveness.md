# ReadError enum expansion and exhaustiveness

When the accepted TCP Reactor gained outbound send accounting, ReadError
was extended with TooLarge, OutboundBudget, and ConnectionBudget.
WireIngress's close/retry paths still matched only the original three
variants, which would cause a Rust non-exhaustive match compiler error.

The control-plane close paths now cover the full enum. Only Closed,
Full and OS wake Io are expected for Close/Resume; the new
write-admission budget variants are impossible through those methods,
but are handled conservatively as deferred close errors, retaining
their bounded retry behavior and fail-closed max_sessions cap.

This is a static source correction; compilation was not executed.

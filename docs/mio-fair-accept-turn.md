# Fair bounded TCP accept admission per Mio poll turn

A continuous stream of rejected incoming connections can prevent
listener.accept() from ever returning WouldBlock. A single unbounded
accept drain would monopolize the shared Mio poll thread and starve
existing sockets and Actor backpressure handling.

The TCP reader now processes at most 128 accept ATTEMPTS per event turn.
Denied source-IP connections count toward the attempt budget, so a
flood of denied peers cannot bypass fairness control. If it stops
because the batch budget is exhausted, it retains virtual listener
readiness and immediately returns to existing ready socket processing
before attempting the next batch. WouldBlock clears the virtual
readiness; a subsequent OS LISTENER event re-enables it.

The configured max_connections and max_per_ip limits remain enforced.
This is source-only, not a measured fairness or DoS-resistance claim.

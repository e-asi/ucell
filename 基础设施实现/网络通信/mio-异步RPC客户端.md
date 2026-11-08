# Mio nonblocking Actor Wire TCP client (source prototype)

WireClient::connect establishes an outbound Mio TCP connection on
a Host control thread with a bounded connect deadline and a default
loopback-only plaintext policy. Its ONE worker owns the socket
throughout the client lifetime; no thread is created for each request.

ClientHandle::call(WireEnvelope, timeout) registers a request with
WireCallBook, allocates its never-reused correlation ID, encodes the
canonical request, reserves bounded outbound bytes BEFORE enqueuing
it and returns a CallReceipt immediately. The Actor caller must NOT
block on the receipt; a Host task may await it or poll it.

The worker drives FIFO nonblocking writes and ReplyDecoder receives
responses over the same connection. It checks request ID, Actor type
and Schema version against the pending CallBook. Expired replies are
ignored, mismatched identities fail closed, and malformed responses
terminate the connection. All outstanding receipts complete Closed
on a terminal TCP failure or shutdown. Pending write memory is
refunded on completion, rejection or worker exit.

A source-only loopback test pipelines two calls over the same TCP
session through ActorWireServer and checks request correlation.
This is still plaintext/Mio readiness; authenticated TLS and native
Windows IOCP are NOT implemented. No tests executed.

# Source-level regression for duplicate reply and client teardown

Tests now exercise:
- Cloning a per-request WireReplyPort and attempting two responses.
  Only the first successful admission is accepted; the other returns
  ReplyError::AlreadySent, and the client receives exactly that Value.
- Shutting down a client with an outstanding RPC for which the server
  will not respond. Its receipt resolves CallError::Closed and both
  pending-call entries and outbound write byte reservations are empty.

The tests target a real local TCP socket and Actor Runtime, but have
NOT been compiled or executed. They do not demonstrate network
exactly-once delivery or crash consistency.

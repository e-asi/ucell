# Exactly-one admitted response per cloned WireReplyPort

WireReplyPort now carries one shared AtomicU8 state per inbound request,
not one flag per cloned port. Only a caller that wins the 0->1 compare
exchange can encode and submit a response. Once the bounded OS Reactor
accepts the write command, the port stays terminal (2), and all other
clones return ReplyError::AlreadySent.

If serialization or command admission fails, no response has entered
the socket writer, so the state is reset to 0 and a later caller can
retry. A zero request_id always rejects replies.

This enforces one locally ADMITTED response per originating request
capability. It is not an end-to-end exactly-once delivery guarantee;
a lost TCP reply can still require a durable replay protocol.

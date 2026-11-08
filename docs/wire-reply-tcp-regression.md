# TCP same-session request/reply and fire-and-forget regression

Two source-only integration tests for ActorWireServer::bind_routed:

1. A real localhost client sends a canonical ucell-wire request with
   nonzero request_id. The RoutedWire business Actor uses its reply
   capability to send a canonical UCELRPLY frame on the same socket.
   The client reads the framed reply and verifies Actor type ID,
   schema version, request ID, status and result Value.

2. Request ID zero is reserved for fire-and-forget messages. The
   Actor is allowed to process the request, but a reply attempt returns
   ReplyError::Uncorrelated and does not enqueue any socket write.

These regressions are not evidence of exactly-once delivery,
authentication or throughput. They have not been compiled/run.

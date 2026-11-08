# Same-socket Actor Wire request/reply

ActorWireServer::bind_routed forwards RoutedWire messages to a business
Actor. Each contains the validated canonical request and a WireReplyPort
bound to the exact originating Mio TCP connection, actor type, schema
version and request_id.

    let _ = request.reply(ReplyStatus::Ok, Value::U64(123));

The reply is encoded as the separate UCELRPLY response frame and
queued on the SAME socket. No application-maintained global connection
map, raw fd, or per-request thread is required. A zero request_id
cannot be replied to. The status and result are owned values.

When a downstream Actor mailbox is Full, ingress unwraps the rejected
RoutedWire and requeues the original WireEnvelope without creating
duplicate messages or granting further read credits. The send receipt
means kernel socket bytes were accepted, not peer processing or
crash-durable delivery.

Source implementation only; no compilation or socket test executed.

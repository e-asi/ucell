# Bounded Mio accept/read Actor transport (source prototype)

ucell-net::read_reactor owns a real nonblocking listening socket and a
Mio Poll loop for multiple TCP client connections. New connections and
received data are delivered as typed ReadEvent messages to a specified
ActorRef<ReadEvent>, with no worker thread per client.

Key safety and load-control properties:
- max_connections bounds accepted sockets; the listener deregisters
  while full and resumes when capacity is available.
- Each individual read chunk is limited to at most 64 KiB and each
  connection receives at most 256 KiB of processing per reactor turn.
- If ActorRef::try_send returns Full, the Reactor retains ONE pending
  event for that connection, deregisters its readable interest and
  retries delivery on a bounded 20ms interval. This prevents runaway
  socket buffers from flooding a slow Actor mailbox.
- If the Actor has stopped, the reader terminates instead of silently
  collecting unlimited undeliverable messages.
- Closed events preserve per-connection ordering behind earlier Data.
  User-initiated explicit Close does not synthesize an extra event.

The socket is OS-owned in the Host; no raw native guest pointers are
retained in a reactor. Higher-level Actor message decoders and signed
guest version pinning must be integrated at the transport boundary.
This Mio readiness design is not a native IOCP overlapped receive driver.

No compilation, test, sanitizer, stress or throughput benchmarking
was executed in the source-first development phase.

# Shared full-duplex Mio response transport

TcpReadReactor now also queues finite nonblocking writes on its OWN
accepted sockets. ReadHandle::send returns a SendReceipt that resolves
when all bytes were accepted by the kernel socket or a terminal failure
occurred. Sending does not require an inbound read credit.

Each write is limited to 1 MiB + prefix, and the Reactor reserves up
to 32 MiB of total outstanding payloads, including queued commands
and partial writes. The same Mio connection registers READABLE and
WRITABLE interests as needed; 256 KiB per socket per turn prevents
one large response monopolizing the event loop.

Reservations are returned on successful completion, unknown socket,
explicit close and shutdown, including drained-but-unprocessed commands.
Source tests demonstrate writing while inbound reads are paused.

This acknowledges OS socket writes, not peer delivery/durability,
and is not a production IOCP overlapped completion driver.
No compilation or tests executed.

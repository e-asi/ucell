# Multi-socket nonblocking TCP write reactor

ucell-net::write_reactor uses one Mio OS-readiness poll thread for
MANY registered TCP sockets. It accepts bounded cross-thread commands,
uses one shared ucell-io::OperationTable for generation-tagged OpToken
tracking, and holds RetainReason::NativeIo pins on every queued or active
native-owned buffer until a confirmed send completion.

The nonblocking worker handles short writes, WouldBlock/Interrupted,
cancelled tokens, peer errors, connection close and reactor shutdown.
WriteReceipt returns the final IoResult and cancellation flag.
Partial successful bytes remain visible: cancellation never pretends
those bytes were rolled back from the network.

The caller registers an already-connected standard TcpStream. Actor
workers MUST use nonblocking submit/poll paths, not synchronous socket
connect or WriteReceipt::wait. This is a readiness-based implementation
using Mio; on Linux Mio typically uses epoll, on Windows its readiness
backend is implementation-dependent. This is NOT a bespoke IOCP
overlapped API, nor a full TCP/TLS/HTTP/2 Actor network stack.

This is a native I/O development milestone, not a tested/benchmarked
performance claim. Cross-platform crash/cancel/fuzz/soak tests remain
pending. No compilation or runtime tests performed.

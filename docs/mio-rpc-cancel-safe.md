# Best-effort cancellation without truncating TCP Wire frames

ClientHandle::cancel(request_id) removes a pending call from the
bounded WireCallBook and resolves its CallReceipt as Cancelled.
The single Mio worker checks a call's local pending/deadline state
BEFORE writing its first byte. A cancelled or expired request that
has not begun transmitting is discarded with full write-byte refund.

If even one byte has already been accepted by the OS socket, the
worker MUST finish sending the full canonical frame: truncating a
partially transmitted frame would corrupt every later UCELWIRE
request in the same TCP stream. The discarded response is then
ignored because its CallBook slot no longer exists.

Cancellation may race initial transmission and is deliberately
BEST EFFORT. It neither reverses remote execution nor provides
exactly-once effects or cancellation acknowledgement from the
remote Actor. Strong distributed cancellation requires an
authenticated request cancellation protocol and server ownership
epochs. No tests have been run.

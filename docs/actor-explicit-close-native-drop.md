# Explicit Actor shutdown and native-safe mailbox cleanup

ucell-runtime ActorRef::close closes a typed Actor address, prevents
future try_send admission and atomically detaches queued messages.
All message Drop implementations run AFTER releasing the mailbox
mutex, including native CodeImage pins and callback captures. An
already-executing handler is allowed to finish; forced cancellation
of native code is not attempted. StopReason::ExplicitClose reports
the terminal reason. Concurrent close calls are idempotent.

ActorTask::terminate now uses the same lock-free destruction policy
for normal HandlerStopped and Panicked paths. This prevents shutdown
from deadlocking if a dropped native resource re-enters Actor state.

ActorWireServer owns an explicit reference to its internal ReadEvent
Actor. Server shutdown first closes that Actor, then joins the Mio
socket reader, then joins its retry worker. Drop invokes the same
idempotent shutdown. No post-shutdown inbound ReadEvent may be
admitted to the service's internal Actor mailbox.

Regression tests are source-only and not executed.

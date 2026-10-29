# Restoring suspended async frames from retained releases

ReleaseManager now offers resume_interpreted_async and resume_native_async
as distinct operations from spawn_interpreted_async/spawn_native_async.

New work is admitted ONLY on the active signed native release. Restoring
an unfinished invocation is allowed on the ORIGINAL still-retained signed
release, even after the default has changed to a newer image. The manager
acquires a classified RetainReason::Continuation pin while holding its
release lock and schedules the suspended frame through the Actor runtime.

Waiting frame reattachment does not redispatch the external effect;
the caller must recover a trustworthy existing pending request record
from a durable inbox, pass its original request ID, and arrange completion
or cancellation. A mismatched ID is rejected by the Frame event boundary
and, for native code, also by the Guest's compiled frame-state check.

If the original image is not prepared/retained, restore is rejected:
a signed old image must be reverified and loaded from a trustworthy package
before its frame can execute. This source implementation is not a durable
exactly-once inbox or automatic cluster failover protocol.

No compiled or runtime gate has been executed.

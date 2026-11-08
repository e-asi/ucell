# Signed-release bounded external-effect API

ReleaseManager now exposes offloaded variants for new active-release
source and native continuations:
- spawn_interpreted_async_offloaded
- spawn_native_async_offloaded
- spawn_durable_interpreted_async_offloaded

They retain the active signed CodeImage under the ReleaseManager lock
and submit external effect callbacks to an explicitly supplied bounded
EffectHandle, not directly to an Actor M:N scheduler worker.

The Host clones CodeImage residency into queued jobs, so cancelling an
Actor does not unload native callback code while a job remains live.
Durable offloaded work fsyncs the Intent BEFORE queue submission, and
a failed queue admission remains conservatively marked uncertain.

This is not a true IOCP/epoll completion driver; it is a bounded compatibility
bridge for blocking third-party APIs. Full validation is deferred.

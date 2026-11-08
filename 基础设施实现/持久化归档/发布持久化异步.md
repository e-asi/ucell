# Signed-release durable async lifecycle API

ReleaseManager now exposes four optional durable Actor async entry points:
- spawn_durable_interpreted_async
- spawn_durable_native_async
- resume_durable_interpreted_async
- resume_durable_native_async

The spawn methods accept ONLY the current active, already verified signed
release. The resume methods require a still prepared/retained ORIGINAL
signed CodeImage and cannot turn an old frame into a new release's state.

All methods acquire RetainReason::Continuation residency pins under the
same release lock protecting active/default version transitions. The
durable Host stores a canonical waiting frame and IntentLogged record
before invoking external effects. It commits the canonical reply BEFORE
resuming Guest execution and replays already-Committed replies on recovery.

The application provides a stable durable ActorKey + fenced incarnation and
owns the Inbox journal. None of these APIs guarantees exactly-once effects
against an external service. IntentLogged entries without committed
results remain Uncertain until reconciled, never automatically resubmitted.

This is source-level work only, not yet integrated with node consensus,
OS completion APIs, crash torture or an external transaction coordinator.

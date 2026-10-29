# Reattach waiting work without repeating the effect

The unified Actor async host supports three start states:
- New => send Begin.
- Yielded => send Continue, NEVER Start.
- Waiting(correlation_id) => enqueue NOTHING; the external effect has
  already been issued and only the matching Reply/Timeout may resume.

spawn_restored_pinned verifies a canonical source frame against the original
ContinuationPlan and typed CodeImage pin before scheduling. Its pending
request ID is taken directly from the verified frame, preventing Start
replays. spawn_native_restored_pinned supports the optional native ABI
using an explicit persisted request ID and the SAME original pinned image;
the native Guest independently checks its opaque frame correlation.

The driver remains fully actor-mailbox serialized. The Host must arrange
independent durable external-request replay policy; it must NEVER submit
a second effect simply because a waiting frame was reattached.

No compilation or runtime verification has occurred in this source phase.

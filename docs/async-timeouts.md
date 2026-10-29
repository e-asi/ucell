# Async deadlines and pinned native timer callbacks

ReplyPort::schedule_timeout uses a shared, bounded TimerService rather
than creating a thread per awaited call. A timeout is delivered as a
serialized Actor mailbox event, subject to request-ID and actor state
validation; late completions from a previous awaited request are ignored.

A successful effect provider should cancel its TimerId when it delivers
a reply. A late timer callback may still be dispatched after successful
completion and will be rejected by the closed Actor or stale Frame.

TimerService::schedule_pinned takes a classified native CodeImage ImagePin
(RetainReason::Timer), wrapping the FnOnce using PinnedCallback.
Cancellation drops the callback's captured resources before releasing
the associated native CodeImage guard. On firing, the callback runs
before the same pin is released.

The deadline service remains in-process and at-most-once. It is not an
OS I/O completion guarantee, distributed timer, or a guarantee that
already-published external side effects can be undone. No tests ran.

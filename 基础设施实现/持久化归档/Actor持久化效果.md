# Durable Actor async effect barrier (prototype)

ucell-async-host now provides spawn_durable_pinned (source) and
spawn_durable_native_pinned (signed native ABI) with an explicit stable,
fenced ActorKey and Arc<DurableInbox>.

Execution flow:
1. The Actor runs its continuation until Step::Waiting.
2. Frame::checkpoint_waiting obtains the exact post-await canonical frame.
3. The Inbox fsyncs Prepared(frame, release_id, request fingerprint).
4. The Inbox fsyncs IntentLogged BEFORE invoking the external effect callback.
5. The effect provider submits I/O through its own nonblocking executor;
   ReplyPort enqueues a correlated reply.
6. Before the Actor invokes guest continuation on Reply, it fsyncs the
   committed response and only then resumes the next state.
7. A duplicate already-Committed request replays the saved response.
8. A previously IntentLogged request is Uncertain and is NOT reexecuted
   automatically: the external effect may or may not have happened.

Host does not infer durable identity from process-local ActorId.
The application must supply the stable owner/fencing key. An already
completed response is repeatable, but an external DB commit is NOT atomic
with the local Inbox journal; production exactly-once requires an
idempotent external API or shared database transaction/reconciliation.

Journal size, synchronization, CodeImage retention and OS specifics
still require final crash/fuzz/soak validation. No builds or tests run.

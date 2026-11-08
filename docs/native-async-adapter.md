# Native async extension adapter (experimental)

ucell-native-async contains a NativeMachine implementing ucell-coro's
Continuation trait. It invokes the OPTIONAL ucell_guest_async_v1 symbol
under an Arc<CodeImage> lifetime guard.

A native frame is a canonical ucell-schema Value byte snapshot. All input
and output pointers are scoped to each ABI call; no guest/native pointers
may be retained across suspension. On BufferTooSmall the guest callback
may be retried with the SAME old frame, and MUST be side-effect-free.

On Waiting, the NativeMachine validates the returned frame and effect
descriptor, commits its owned next frame, then exposes AwaitRequest
through the NativeOutbox. The Host must dispatch that request after
the ABI call completes and only resume on the matching request ID.

The adapter validates reply payload, output lengths, required buffers,
step kind and reserved fields. It bounds buffers to MAX_BYTES and
limits resizing to five attempts. No external effect is dispatched
by the native guest itself.

Cancellation discards host-owned canonical frames; the ABI explicitly
forbids native resources/pointers inside serialized frame state. The
originating CodeImage remains pinned until the Frame is destroyed.
Native functions may still run arbitrary code or block workers;
security and scheduler preemption cannot be guaranteed for trusted
DLL/SO guest code.

The native Actor compiler has not yet generated this ABI extension,
and the native adapter is not yet wired into the generic async mailbox
host. No builds, tests or native execution have occurred.

# Fail-closed transport command admission and OS reactor shutdown

The read and write Reactor command admission paths now check an
explicit stopped flag while holding the same mutex as the sender
channel. When the OS readiness worker exits because of shutdown
or a kernel poll failure, it first sets stopped and TAKES the
command sender under that mutex. Only afterward does it clean up
connections and drain already accepted commands.

A concurrent caller can no longer successfully enqueue a command to
a dead worker after its final queue drain. The writer completes every
accepted but unprocessed OpToken as Cancelled before returning, so
the associated immutable buffer and NativeIo CodeImage pin are not
leaked indefinitely. The reader rejects later Close/Resume commands.

These source changes provide a process-local shutdown fence, not
cross-process distributed fencing or an OS-kernel IOCP completion
guarantee. Integration tests have not been executed.

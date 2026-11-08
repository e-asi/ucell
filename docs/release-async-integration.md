# Release-managed interpreted async frame prototype

ReleaseManager::spawn_interpreted_async accepts only the currently active
signed native release ID, acquires its RetainReason::Continuation residency
pin while under the release lock, then dispatches a restricted .cer
ContinuationPlan as a bounded Actor mailbox task using ucell-async-host.

In-flight work retains the old release's CodeImage and pin even after the
default release has been activated to a newer version. The pin is released
after guest frame cleanup on completion/cancellation. A new invocation
cannot be started using an inactive release ID.

This is an INTEGRATION BRIDGE, not native execution of compiled .cer async
functions. The compiler-native await ABI is still a blocking P0. Effect
callbacks must be nonblocking and submit I/O to independent executors;
external side effects cannot be transactionally undone on cancellation.
The source has not been compiled or exercised under the user-requested
source-only phase.

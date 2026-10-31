# Native CodeImage destructors must run outside global registry locks

Both ResidencyRegistry::reclaim and CodeRegistry::reclaim previously
removed the LAST strong Arc<CodeImage> while holding their global
Mutex. CodeImage.keepalive may contain a loaded DLL/SO handle,
native destructor, NIF resource or callback that queries the same
registry. Running it while holding the registry lock can deadlock
a hot upgrade, block unload diagnostics and freeze other Actors.

Both reclaim paths now DETACH retired image entries under their
respective locks, explicitly release the locks, then drop the
retired native code resources. All version/pin/reclaim eligibility
checks remain atomic with respect to concurrent registry mutations.

Source-only regression fixtures attach a keepalive resource whose
Drop reenters its own registry. The test would deadlock on the old
implementation and return on the new lock-external destructor path.
No tests have been executed.

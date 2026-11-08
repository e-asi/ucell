# Atomic signed-release registry publication ordering

ReleaseManager::prepare previously installed the new signed
WireRegistry message catalog BEFORE registering and publishing the
matching native CodeImage. If lifecycle registration failed after the
catalog change, running Actors could observe message schemas with no
corresponding prepared release.

The updated prepare path constructs an entirely validated registry
snapshot first, then performs its final lifecycle capacity/duplicate
checks and CodeImage registration, inserts the Prepared release
under the state lock, and only then publishes the validated whole
WireRegistry directory via an infallible swap. There is no failure
path after visibility of the new message catalog. Existing
install_catalogs still validates before replacement.

install_prevalidated detaches the previous RwLock map and destroys its
schema Arc entries AFTER the registry lock is released.

This protects in-process publication ordering, not durable cross-node
atomic activation or rollback of external I/O. Tests are unexecuted.

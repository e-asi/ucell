# ReleaseManager: experimental signed native releases

This source-only implementation combines the experimental ARB verifier, content-addressed cache, OS DLL/SO loader, CodeImage guards and Actor state migration.

- prepare(bytes, module_path, version, schema) **verifies signed bytes**, checks signer, runtime ABI, target, release counter, creates a pinned program version and stages it in the protected cache.
- activate(release_id) atomically selects the **default** program for future Actors. It does not modify running Actor state or pinned code.
- migrate_actor(actor, release_id) invokes a native state converter under the Actor's exclusive lock, validates shadow state and swaps its handler+state together.
- retire_unused() removes non-active release program registrations only when no Actor program ref remains. CodeImage Arc guards control actual DLL/SO lifetime.

Limitations: in-memory antirollback policy does not survive host restart; library loading may run constructors; no complete transitive DLL/SO trust verification; no durable release transaction, fleet-wide rollback or retention admission watchdog. It is forbidden to load untrusted code. Untracked callbacks/drop glue/raw pointers remain a P0 safety hazard. Production rollout requires the full ARB v1 canonical format, trust-store persistence and upgrade gates in the root plan.

This code was committed without intermediate compilation or tests.

# Signed wire catalog loading in ReleaseManager

The experimental ReleaseManager::prepare path now reads an optional
metadata/message-catalog.bin entry from the VERIFIED ARB bundle.
The entry must have resource kind 2; decoded Actor type ID and version
must equal the state schema used for the native guest loader.

Before the OS attempts to load native code, the catalog is checked
against existing committed signed catalogs for retained messages:
- all published handler IDs keep their names and output types;
- old argument IDs/types/names remain compatible;
- newly appended arguments have typed defaults.

The final prepare admission repeats the compatibility check and atomically
publishes a replacement registry via WireRegistry::install_catalogs.
Code version admission and catalog installation share the ReleaseManager
state lock. Readers always observe a fully published catalog directory.
Call ReleaseManager::wire_registry() to obtain the shared directory,
and pass the Arc to VersionedActorRef::call_wire / send_wire.

The catalog is optional only for legacy handwritten guest modules; their
unversioned messaging does NOT acquire interoperability guarantees.
Signed catalog records are deliberately retained while the Host process
runs, even after an old DLL is retired, so that older wire senders can
continue translating to an active newer handler.

This does not yet provide multi-process wire negotiation, authenticated
network transport, durable catalog storage or the final canonical-CBOR
ARB v1 release profile. No intermediate compilation/test was performed.

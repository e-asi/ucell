# Native .cer Actor message catalog

actor-generate / actor-build now emits:
- src/lib.rs and Cargo.toml: bootstrap native GuestV1 library
- initial-state.bin: complete canonical initial Actor state
- state-schema.txt: Actor state field numbers / type ID / version
- message-catalog.bin: deterministic canonical message directory

message-catalog.bin stores the Actor type ID, schema version, and each
published handler ID, name, positional parameter field ID/type/default and
return kind. The compiler emits this from the same AST that produces
native handler dispatch, so the catalog and generated guest cannot diverge
by manual schema transcription.

A runtime can decode a signed bundle's catalog using
ucell_wire::MessageCatalog::decode, then construct an unpublished
ucell_wire::WireRegistry::from_catalogs for all known versions. A failed
catalog aborts construction without publishing a partially populated
registry. The running Host performs message adaptation under the Actor
state/handler migration mutex in ucell-app.

This is still an experimental internal catalog profile, not the final
canonical-CBOR ARB v1 or a production remote wire format. There is no
authenticated external message transport, and the registered catalogs
must come from signed bundles in production.

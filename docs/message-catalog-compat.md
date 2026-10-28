# Versioned message catalog compatibility policy

A MessageCatalog is a deterministic canonical ucell-schema encoding of an
Actor's message directory for one state schema version. It includes stable
Actor type identity, message version, handler IDs and names, positional
parameter field IDs/types/defaults, and return kind.

Before installing a set of signed catalogs, WireRegistry::from_catalogs:
- validates each declaration, unique IDs and nonzero field IDs;
- rejects reusing an existing handler ID for a different name;
- rejects changes to the established handler return value kind;
- rejects deleting/renaming/retyping an existing parameter ID;
- permits adding new parameters only with typed defaults;
- constructs an unpublished registry and only returns it on success.

WireEnvelope frames have a 1 MiB cap and require canonical argument Record
payloads. Their SHA256 checksum is for accidental integrity only, NOT
authorization. Cross-node authentication, nonce/replay policy, versioned
reply encoding and final interoperable wire/ARB specifications are pending.

These are source-level semantics; no compilation or execution has been
performed yet.

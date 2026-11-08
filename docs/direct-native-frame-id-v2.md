# Direct native async frame identity v2

Both native compiler backends now bind suspended frame identity to:
typed MIR fingerprint, Actor type ID, schema version and length-prefixed
qualified function name. Each backend uses its own domain-separated
SHA256 label because the serialized direct Rust Guest frame format
is not the same as the LLVM bridge frame format.

This prevents accidental native frame restoration across logically
distinct Actor types, schema versions, symbols or backends even if
their scalar MIR instructions are identical. It does not authenticate
untrusted binaries: signed CodeImage residency and package validation
remain independent requirements.

A source test ensures changes to type/schema/qualified name mutate
the emitted FRAME_ID. The old direct-plan-only digest is intentionally
not accepted; upgrades must use explicitly validated frame migration.
No build/tests have run.

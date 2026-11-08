# Explicit additive Actor migration compatibility gate

Use:

    cargo run -p ucellc -- actor-check-upgrade \
      examples/cer-player/v1.cer examples/cer-player/v2.cer Player 1 2

This does static, conservative comparisons WITHOUT executing or loading native
code. It requires both versions to be eligible for the bootstrap Actor compiler.

Accepted:
- Same stable type_id and strictly increasing state_schema version.
- Original field IDs retain exactly the same field names and scalar types.
- New fields have canonical typed default values, even if source order changes.
- Old handler names remain available with unchanged parameter/reply types.
- New handlers and additive fields.

Rejected:
- Reusing an old field number for another meaning/type.
- Deleting old state fields, removing old message handlers.
- Changing old handler request or reply type/arity.
- Lack of defaults, type identity changes or invalid version ordering.
- Async or unsupported migration syntax the bootstrap backend cannot compile.

THIS IS NOT a complete multi-version wire compatibility checker. Positional
request argument IDs and handler string names remain an experimental envelope.
DAG-style adapters, routing on message type ID, explicit pure migrations and
rolling upgrades across nodes still require implementation.

The check runs against canonical initial snapshots, not every possible state;
real Actor migrations MUST validate each live state under the state lock. No
compilation/testing was executed during this source-only development phase.

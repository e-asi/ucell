# Explicit Actor wire contract — bootstrap profile

Stable state field numbers must be explicitly declared using @id(u32):

    actor Player {
      state {
        @id(1) gold: i64 = 0,
        @id(2) energy: u64 = 100
      }
      on Deposit(amount: i64) -> i64 { state.gold += amount; return state.gold; }
    }

The native Actor compiler refuses state declarations without explicit field IDs;
zero and duplicates are invalid. Field names do not control layout identity.
Reordering source fields preserves canonical Record field IDs, but removing or
changing an old field remains a backward-incompatible migration without an
explicit converter.

Provisional message envelope for the first generated native guest:

    Value::Record({0: Value::Text("Deposit"), 1: Value::I64(50)})

Entry 0 selects the handler. Arguments are positional IDs 1..N. This envelope
is temporary; stable message type IDs, typed schema IDs, request correlation,
and version-negotiated wire adapters must replace it before an interoperable
ARB/ABI specification can be frozen.

The generated initial-state.bin is a canonical ucell-schema::Value encoding
and state-schema.txt contains the compiler-calculated type identity. The
schema-type identifier is SHA256("ucell.Actor.type_id.v1\\0" ||
UTF8(module) || 0 || UTF8(actor-name)) truncated to the first 16 bytes as LE
u128. This ID algorithm is experimental and must be frozen/versioned before
wider compatibility is claimed.

Current Actor compiler is a bootstrap Rust cdylib emitter for synchronous
scalar handlers, not yet the planned native LLVM continuation compiler.
No intermediate compilation/testing has occurred.

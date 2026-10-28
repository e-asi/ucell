# Bootstrap Actor stable IDs

Both state fields and message handlers require explicit unique nonzero IDs.

    actor Player {
      state { @id(1) gold: i64 = 0 }
      on @id(1) Deposit(amount: i64) -> i64 {
        state.gold += amount;
        return state.gold;
      }
    }

The current experimental canonical message envelope is a Record with
field 0 containing Value::U64(handler ID) and positional arguments in
fields 1..N. Example: Record({0: U64(1), 1: I64(50)}).

Published IDs must never be recycled. State ID order is not derived from
source line order. The actor-check-upgrade command checks state identity
and old message handler signature continuity; it does not yet implement
the final versioned independent message wire schema.

The state type identity is SHA256 of
"ucell.Actor.type_id.v1\0" || UTF8(module) || 0 || UTF8(actor-name),
truncated to the first 16 LE bytes. The algorithm, envelope and ABI are
provisional pending a frozen interoperability specification.

# Forward-only additive migration rules (S0)

Schema::adapt now rejects a lower target schema version before copying any
fields. ProgramCell::migrate and migrate_additive also reject a target
schema version lower than the currently executing Actor state version.

State conversion still occurs under the Actor's exclusive handler lock
using a shadow snapshot, with version and type identity checked before
publishing new code and new state together.

A release rollback after external side effects is NOT transactionally safe.
A future explicit, pure reverse adapter may permit controlled rollback,
but automatic backward migration must never silently remove state fields.
These rules have only been implemented in source; they have not been tested.

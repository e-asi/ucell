# Explicit response Schema migrations

WireResponseRegistry maps the ACTUAL version of the hot-upgradable
Guest that produced a Value to the older/newer response schema
expected by its TCP caller.

The identity path is only allowed when versions MATCH. Otherwise
an explicitly registered (actor_type_id, execution_version,
client_version) conversion callback is mandatory. Duplicate
registration and invalid version identities fail; converter panics
are isolated and callbacks execute outside the registry mutex.

Response adapters should be pure, fast and total on valid input:
they execute in the Actor completion turn. Failed or absent
conversions are never silently relabelled as the old version.
This registry is in-process; cross-node synchronized deployment
and signed response migration code remain future work.

No compilation/tests have run.

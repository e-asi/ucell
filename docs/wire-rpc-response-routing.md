# Hot Actor replies require explicit cross-version response migration

The default bind_versioned_routed now carries an empty conversion
registry. If the Actor executes at the SAME schema as the request,
an identity result is legal. If execution is a DIFFERENT version,
the Host MUST register a response adapter with
bind_versioned_routed_with_responses.

The actual execution version is captured during the Actor's state
transaction under the migration mutex. The reply callback uses
WireResponseRegistry to convert from actual execution_version to
request client_version before serializing UCELRPLY. Missing adapters
return Unavailable/Null; converter failure or panic yields
GuestFailure/Null, never an incorrectly relabelled successful Value.

The live V1→V2 test registers an explicit V2→V1 identity converter
for a stable scalar result. Structured response changes need real
type-aware converters; all tests remain SOURCE ONLY.

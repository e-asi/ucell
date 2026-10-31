# Replay vs live Actor V1-to-V2 migration acceptance source

A stateful GuestProgram increments its counter for each distinct
versioned Wire request. The test sends request R at V1 (counter=5),
migrates the SAME Actor to V2 with a new default state field, then
replays exactly R. It asserts:

- The second dispatch returns original (execution_schema=V1, value=5);
- The handler is NOT invoked again, so the state counter stays at 5;
- The V2 additive default field remains present after the replay;
- No V2 result migration is erroneously applied to the V1 cache.

This is a source-level proof obligation, not actual executed evidence;
it has not been compiled or run, and the replay cache is not durable.

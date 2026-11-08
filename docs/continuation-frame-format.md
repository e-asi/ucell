# Canonical pointer-free continuation frame (prototype)

ucell-async-vm now supports snapshot() and restore(plan, bytes).

Each serialized frame is a canonical ucell-schema Record:
- field 1: nonzero invocation instance ID (U64, restricted to u32);
- field 2: resume state number;
- field 3: statement offset within the current state;
- field 4: Record mapping numeric frame slot IDs to owned scalar Values;
- field 5: Null, or Record {1: expected request ID,2: result slot/Null}.

Restore verifies:
- matching plan state and statement bounds;
- every numeric slot belongs to the compiled plan and its introduction state;
- slot values have the exact declared scalar/owned type;
- all declared parameters exist;
- awaiting frames correspond to the correct site and request correlation ID.

Frames never contain raw pointers or borrowed Actor state. They stay
pinned to the original CodeImage during suspension; arbitrary migration
to another version's plan is NOT allowed without an explicit, verified
frame-schema adapter.

This is a prototype internal encoding for source-level continuation
lowering. No compiler-generated native GuestAsyncV1 module or runtime
validation has been completed.

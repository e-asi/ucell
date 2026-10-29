# Provisional native async Guest extension v1.0

The synchronous GuestV1 table and its version stay unchanged. An optional
SEPARATE exported symbol, ucell_guest_async_v1, provides GuestAsyncV1.

GuestAsyncV1 carries magic UCELASYN, ABI major/minor 1.0, schema version,
Actor type identity (two u64 values), context and a resume callback.

The resume callback receives:
- ActorHandle (process-local slot and generation);
- the previous serialized canonical frame bytes (never a guest pointer);
- a tagged NativeAsyncEvent with correlation ID and optional payload;
- mutable output byte buffers for the NEXT frame, effect request and result;
- a NativeAsyncOutcome containing Yield/Waiting/Complete/Failed, correlation.

Native status values use GuestStatus::Ok, Invalid, BufferTooSmall and Failed.
Output sizing is bounded. The guest may return BufferTooSmall with required
lengths; it must be deterministic and free of irreversible external side
effects because Host may re-invoke with the ORIGINAL immutable frame.

Effects are descriptions only. The Host must commit the next-frame snapshot
and only then dispatch effect requests. This avoids replaying external I/O
when buffers are resized. Native code MUST NOT retain host buffer pointers,
and cancellation is a frame-level terminal event, not immediate OS cancel.

The loader verifies the separate optional table without changing sync
libraries. Mixed-version suspended native frames require a CodeImage pin and
stay on their original image until terminal completion; migration of active
native continuations remains a future RFC.

This ABI is experimental, not the frozen cross-compiler C standard.
No intermediate build/test has run.

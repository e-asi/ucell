# Offloaded native callback residency classification

ImagePin::reclassify(reason) creates an independent, counted guard for
the same signed CodeImage with a different RetainReason.

The async Host now uses a Callback-classified pin for every queued/running
external effect worker. Cancelling the parent Actor releases its
Continuation pin, but the Callback pin remains until the background
closure and native capture drop glue have completed. RetentionReport
can distinguish these cases without relying on imprecise Arc strong
reference counts.

It is still forbidden to keep untracked raw native pointers after an ABI
call; this guard covers only callbacks submitted through the audited Host
API. Regression tests are written but not executed.

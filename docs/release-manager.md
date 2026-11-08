# Release manager and native lifetime

ReleaseManager prepares only verified signed ARB payloads. The active
release is the default for new Actors; existing Actors retain their code
until an exclusive Actor state migration succeeds.

ucell-lifecycle tracks explicit CodeImage strong pins classified as
handler, continuation, native callback, destructor/drop glue, timer,
and outstanding native I/O. Obtain a pin using
ReleaseManager::pin_code(release_id, reason) BEFORE registering a guest
function pointer or native resource. Retain the pin until final guest
destruction, callback completion, or OS I/O completion, not until
cancellation has merely been requested.

ReleaseManager::retention_report() shows per-reason outstanding pins and
CodeImage Arc strong counts. retire_unused refuses to retire an Actor
program with surviving strong references or registered pins.

This remains an experimental in-process release manager. It does NOT
prove all external native callbacks are registered, persistent release
rollback policy, DLL dependency closure or multi-user file path safety.
The S0 safety gate is not yet passed; Windows/Linux verification remains.

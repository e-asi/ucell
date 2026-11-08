# Signed native async release activation

ReleaseManager::spawn_native_async accepts only an ACTIVE, already
signature-verified native release. It obtains the exact Actor type identity
from the prepared GuestProgram schema, pins RetainReason::Continuation
under the release lock, then constructs the optional NativeMachine using
the protected DLL/SO's ucell_guest_async_v1 export.

Each machine is scheduled through ucell-async-host as one ordinary Actor
mailbox, with budget, async effect outbox, correlated resume, timeout,
cancellation, and one-shot completion. New work uses the current active
release, while already suspended frames continue using their original
CodeImage and hold the classified residency pin.

Effects are data descriptions, NOT executed by the native guest.
They must be dispatched by independent nonblocking Host services after
the frame's next state has committed.

This extension is preliminary and trusted-native only: no execution
of compiled async .cer code yet, no native preemption guarantee,
no formal ABI vector verification, and no production safety assertions.

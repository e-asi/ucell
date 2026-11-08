# Code-bound continuation frame fingerprint (experimental)

Source interpreter frames now carry field 6 = SHA256 of the compiler
ContinuationPlan debug representation; restore rejects different code plans
even if the state/slot count is coincidentally identical. The direct native
scalar backend's serialized frame carries field 5 = SHA256 of its typed
FunctionMir representation, embedded in the compiled DLL/SO constant.

The exact CodeImage MUST still be pinned for the lifetime of a frame.
This digest is a version-confusion/corruption guard, NOT an authentication
signature or a durable interoperable format. Debug rendering is deterministic
only within the same compiler/toolchain revision. A final canonical framed
ABI must replace it with a compiler-independent layout fingerprint, and
signed content must establish the release's integrity and trust.

No compilation or tests executed during this source-only development.

# Explicit response encoding and migration failure status

ReplyStatus::ResponseSchemaMismatch (wire status 5) now indicates that
the destination Actor may ALREADY HAVE COMMITTED state/side effects,
but no registered adapter can encode its result for the caller's
schema. Clients must not assume that an unavailable response means
the original request was never executed, nor retry blindly with a
fresh request ID.

The hot-version reply callback also catches ReplyError::Encode
when the result is not representable in the canonical bounded
UCELRPLY frame (such as an oversized Value). Because no bytes were
admitted, WireReplyPort safely resets its one-shot flag. The callback
attempts a small GuestFailure/Null response using the SAME request ID.
Socket admission failures are still treated as transport failures,
without pretending the remote peer has received anything.

This only fixes semantic error signaling; the durable Inbox protocol
and authenticated execution acknowledgements remain unimplemented.
No tests/builds executed.

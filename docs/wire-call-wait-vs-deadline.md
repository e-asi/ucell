# Distinct RPC deadlines vs local receipt wait timeouts

CallReceipt::wait(timeout) is a local blocking wait on a Host thread.
When its caller-supplied wait duration elapses, it now returns
CallError::WaitTimeout (not Expired). The consumed receipt's Drop
aborts its local pending CallBook slot and notifies its owning
network worker to reclaim unsent queued frames.

CallError::Expired remains reserved for the ACTUAL registered RPC
deadline enforced by WireCallBook::expire/complete. Both errors
remain ambiguous about remote execution: a server may have already
performed the business effect. Durable end-to-end completion and
authenticated cancellation acknowledgements are separate P0 work.

Source test asserts the distinction and slot release. Not run.

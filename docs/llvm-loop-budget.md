# LLVM scalar backend: bounded loop safepoint

The scalar MIR emitter inserts PollBudget at each while-loop header.

Previously PollBudget was emitted as a comment and did nothing. The native
textual LLVM backend now allocates a per-function i64 budget initialized
to 1,000,000 and at each PollBudget instruction:
1. Loads the remaining budget.
2. Traps (llvm.trap) when it reaches zero.
3. Decrements it for the next iteration.

This is a deterministic finite-loop-iteration safety guard, not a true
scheduler preemption or continuation yield. It also does not stop a blocking
native FFI call or an untrusted dynamic library. The hardcoded budget is an
M0 prototype policy to be moved to the Actor scheduler's dynamic reduction
accounting once stackless async state-machine lowering exists.

No actual compilation or runtime testing has been run at this checkpoint.

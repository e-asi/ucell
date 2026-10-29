# i64/u64 checked LLVM scalar code generation

The early synchronous .cer MIR/LLVM prototype supports typed u64
parameters, locals, return values, nonnegative literal coercions,
checked compound arithmetic and unsigned ordering. A signed i64 value
cannot be silently reinterpreted as u64; the literal coercion is only
available for nonnegative constants.

The emitted LLVM uses uadd/usub/umul.with.overflow.i64 intrinsics for
unsigned arithmetic, udiv/urem for unsigned division/remainder (after
a zero-divisor trap), and icmp ult/ule/ugt/uge for unsigned ordering.
Signed i64 retains checked overflow and signed comparisons.

The public C ABI still represents both i64/u64 as 64-bit machine words,
but this is NOT a full generic typed ABI or validated LLVM integration.
Scalar function calls remain restricted and require further cross-module
signature typing, ownership and effect verification. In particular
native Actor/async codegen remains separate from this scalar MIR backend.

All changes are source-only and not compiled or benchmarked yet.

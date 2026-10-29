# Direct LLVM async short-circuit semantics

ucellc-async-llvm now lowers logical `&&` and `||` to real LLVM
branch/phi diamonds instead of eagerly evaluating both operands. This is
important because the right-hand side may contain checked integer arithmetic
that would otherwise fail even when the left side logically determines
the result. Nested logical expressions and checked arithmetic maintain
correct predecessor labels for the final SSA phi. The source-level MIR
still prohibits nested assignments, arbitrary side effects and awaits
inside the expression.

The generated native code uses no interpreter for these expressions.
No LLVM compile, disassembly or runtime conformance tests have been run.

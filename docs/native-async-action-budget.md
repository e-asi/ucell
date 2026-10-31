# Bounded native execution work inside async resume states

Finite if/else branches are not a license to emit arbitrarily large
unpreemptible native code in one Actor scheduler turn. The typed MIR
verifier now imposes a maximum of 1024 action nodes per resume state,
including all recursive conditional arms and nested blocks. It uses
checked arithmetic and a finite branch-depth bound (32).

This is a conservative static bound, not a cycle-accurate instruction
budget. Arithmetic expressions and raw native library calls still
need their own per-turn/safepoint cost accounting. Unbounded while
loops, conditional await, arbitrary recursive functions and
suspending borrowed references remain unsupported.

The regression creates a verifier-input MIR state with more than
the allowed number of assignments and requires rejection.
No tests were executed.

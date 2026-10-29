# Typed async MIR for direct compiled continuations

The ucellc-async-mir pass is introduced between the parser's restricted
ContinuationPlan and the future direct LLVM async backend.

    cargo run -p ucellc -- emit-async-mir examples/continuations/native-source.cer

The typed IR consists of:
- stable numeric frame slots with types and introduction states;
- typed scalar constant, copy, unary and binary expressions;
- explicit slot assignments and terminal return actions;
- typed await arguments, deterministic await ordinal, result slot, next
  resume state and completion edge;
- compile-time definite-initialization checking across await states.

The pass rejects arbitrary function calls outside await, state borrows,
nested control flow not yet represented by a CFG, unsigned negative
literals, invalid numeric operators and type mismatch. It never attempts
to lower unsupported programs silently.

The bootstrap AOT-packaged native generator now validates this MIR before
emitting the previous compatibility profile. The next step is emitting
a native direct state machine from this MIR without embedding a parser
or source interpreter in the generated Guest library.

This is source code only; no intermediate cargo commands were executed.

# Direct native Guest finite conditional parity

The generated Rust native Guest backend now emits bounded nested if/else nodes from verified typed async MIR. Both direct Rust and LLVM backends implement the same finite branch semantics. A recursion depth check prevents pathological nesting and the action node budget is independently checked by the MIR verifier. Source tests exercise branching before await. This patch also keeps both branch budget errors explicit rather than silently converting inner errors into arithmetic overflow. Compilation and tests remain deferred to final acceptance.

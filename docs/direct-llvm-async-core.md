# Direct typed LLVM async state-machine core — experimental

The new `ucellc-async-llvm` crate compiles the existing typed
`FunctionMir` directly to LLVM textual IR, including:
- a native `switch i32 %state` resume dispatch;
- typed i64/u64/bool local slot reads/writes;
- checked signed and unsigned add/sub/mul, division and remainder;
- explicit checked arithmetic failure (-2) and bad-state failure (-1);
- scalar await arguments and ordinal/next-state outputs (return 1);
- native completion result (return 2), and a typed effect signature table.

**Interface of the emitted internal function:**

```
i32 ucell_async_<Function>_step(
    i32 state, i64* slots, i64* result, i64* effects,
    i32* next_state, i32* effect_ordinal, i32* effect_len)
```

Slot and effect arrays MUST be validated and allocated by a trusted Host
with the sizes/types specified in the manifest. `bool` uses 0/1 and the
Host must reject noncanonical values. Effect name, argument types and
resume destination type are held in the compiler-produced typed table,
not stored as raw guest pointers.

This is the first genuine LLVM lowering of async *execution logic*. It
**does not yet** emit the exported `ucell_guest_async_v1` C ABI bridge,
does not encode/decode canonical continuation frames itself, does not
implement resume reply validation, and cannot be deployed as a complete
native hot-upgradable Guest on its own. The earlier compiled Rust state
machine remains the functional adapter model until this bridge is built.

The initial profile rejects String and short-circuit expressions rather
than silently changing semantics. Full CFG, nested awaits, memory ownership
and actor state transactions are pending. No compilation or tests performed.

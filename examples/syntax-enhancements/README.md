# Syntax Enhancements Example (`LC-05` / `LC-06` / `LC-08` / `LC-11` / `LC-13`)

Demonstrates the UCell language expressiveness enhancements in one runnable program:

- **LC-08**: Struct field defaults (`level: u64 = 1`) and `..base` record update syntax (`User { level: u1.level + 4, ..u1 }`).
- **LC-06**: `maybe ... ?= ... else ... end` short-circuiting expression with static `Option`/`Result` arm filtering.
- **LC-05**: `name/arity` function overloading (`connect/1`, `connect/2`, `connect/3`) and multi-parameter / `when`-guarded multi-clause functions (`damage/3`, `factorial/1`).
- **LC-11**: Read-only borrow traversal (`for x in &xs`, `[x * 2 || x <- &xs]`) and explicit consuming move traversal (`for x in move xs`).
- **LC-13**: Concise Actor call sugar (`send c.Inc(10)`, `call c.Get()`, `request c.Get()`) resolved statically via `ActorRef<Actor>`.

Run:

```bash
ucell run examples/syntax-enhancements/main.cer
```

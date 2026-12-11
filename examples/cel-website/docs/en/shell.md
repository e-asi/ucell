# Shell syntax and commands

Use `cel shell` to retain definitions, bindings, and local actors across submissions. For a one-off expression use `cel eval`. See the [language syntax](../language/语言参考.md) and [CLI options](cli.md#shell).

## Prompts and submissions

```text
1> count = 20,
... count += 1,
... count * 2.
42
2> count.
21
```

Submit by ending input with a period and pressing Enter. The lexer distinguishes periods in fields, ranges, literals, and comments. A line can contain separate submissions. Use `begin` and `end.` to submit a group of declarations, or enter `abort()` on a continuation line to discard a group.

Use the arrow keys to edit or recall input. Tab completes names, including qualified functions and modules in `load("...")`. Ctrl+C discards a draft. Ctrl+G opens job controls. Commands include `c` to return, `i` to discard or interrupt, and `q` to quit. Unix terminals also expose job control during foreground execution.

## Bindings, expressions, and definitions

`n: i64 = 21.` creates a typed binding. `n += 1.` updates it. Pattern assignments save bindings after a successful full match. Expressions display their last value. A missing optional can use `None ?? 42.`. Definitions such as `double(n: i64): i64 -> n * 2.` remain callable. Submit structs, enums, traits, impls, and actors as complete declarations.

Collections, typed function values, and explicit closure captures can survive later submissions. A consuming call follows the same ownership rules as a file program. When retaining an owned input, use `clone` at the consuming position or choose a borrowing API.

## Strings

```text
1> name = "Cel".
2> "Hello, ${name}".
"Hello, Cel"
```

The Shell applies the source language's UTF-8, escape, and interpolation rules. Use string operations for text and binary operations for bytes.

## Type aliases

Submit `type Score = i64.` and then use it in a later declaration such as `score: Score = 42.`. Aliases resolve to their underlying type. Session introspection shows saved definitions and binding types.

## Inherent methods

Submit the nominal type and its `impl` before calling an inherent method. Call through the receiver, for example `point.get().`. The method resolves against the type's visible definitions and ordinary value rules.

## Receive local actor replies

```cer
actor Worker {
    Reply(value: i64): Option<i64> -> Some(value).
}.
worker = spawn(Worker).
reference = request(worker, Worker::Reply(42)).
receive reference of
    Some(n) when n > 0 -> n;
    _ -> -1;
    Err(reason) -> -2
after 1000 -> -3 end.
```

The session keeps the actor, its current state, and both actor and request refs. Locally traceable refs infer their payload selector. An unknown source needs `receive reference, Worker::Reply of ... end`. A zero timeout checks already queued replies. A late reply can be read on a subsequent submission.

### Wait for the first ready task

```cer
ready(): u64 -> 42.
later(): u64 -> timer:sleep(1000), 0.
select(ready(), later()).
```

Eligible branches must return the same type. The first completed result wins and remaining work is cancelled. For existing requests use `select(clone(refs), 1000)` to obtain an index, then receive using the selected ref.

### Update a running actor

Submit a compatible definition with the same actor name, state field identities and state types. Existing instances switch at the next handler boundary. Active handlers finish with the old code. Queued messages keep their order, and refs remain usable. New initializer values apply to future spawns. Module reload follows the same compatibility rules.

### Migrate actor state

Raise the declaration version, for example `actor Counter version 2`. Existing fields can retain compatible values and new fields can use their defaults. For a changed type, rename, or removal, declare `code_change(1, old)` to produce the full new `State` or an error.

```cer
actor Counter version 2 {
    state { balance: Option<i64> = None(), bonus: i64 = 2 }
    Read(): i64 ->
        case state.balance of Some(n) -> n + state.bonus; None -> state.bonus end.
    code_change(1, old) ->
        if old.total < 0 -> Err("negative total");
           _ -> Ok(State { balance: Some(old.total), bonus: 2 })
        end.
}.
```

The callback is synchronous pure computation on read-only old state. Affected actors pause at handler boundaries while the session checks candidates. If they all pass, definitions, code, and states switch together. A migration error or submission timeout resumes the previous version. `drop("worker")` removes the binding. `stop(worker, Worker)` stops the actor. See [reply patterns](../language/语言参考.md#reply-patterns-and-guards).

## Macros

Submit `-define(answer, 42).` and then `?answer.`. A parameterized form such as `-define(trace(x), {??x, x}).` can return the token spelling and computed value. Use the [macro reference](../language/语言参考.md#macros) for system macros and exports.

### Conditional compilation

Submit a complete block with `-ifdef(NAME).` or `-ifndef(NAME).`, optional `-else.`, and closing `-endif.`. Earlier session definitions can supply conditions. The macro's presence determines selection.

## Session commands

| Command | Purpose |
| --- | --- |
| `help().`, `bindings().`, `definitions().` | Inspect the session and public bindings and definitions. |
| `load("app.math").`, `modules().`, `reload().` | Load, inspect, or refresh module snapshots and dependencies. |
| `drop("name").`, `reset().` | Remove a binding or reset definitions, resources, and local actors. |
| `abort().`, `quit().` | Discard a submission or end the session. |
| `node().`, `nodes().`, `setcookie("...").` | Inspect peer identity or set a named session handshake credential. |
| `:eval EXPR`, `:exports MODULE`, `:purge MODULE` | Use resident code service evaluation, export inspection, or soft retirement. |

The session also recognizes compatibility forms such as `:help`, `:load MODULE`, `:drop NAME`, and `:begin` / `:end`. `user_default::help().` accesses the session command when the current namespace shadows its name.

## Load and reload modules

```sh
cel shell --module-root examples/shell/modules
```

```cer
load("app.math").
app.math.twice(21).
modules().
reload().
quit().
```

The default module root is the working directory. `reload()` publishes a replacement only after verifying all affected dependencies. An existing binding of a changed type can prevent reload. Drop it first if it is no longer needed. See the [complete module session](../../examples/shell/README.md).

## Nodes and cookies

`cel shell --node shell@localhost` creates a named session. `node()` reports the configured name or `nonode@nohost` for an anonymous session. `nodes()` lists connected peers. Start `cel-noded` for discovery, select a peer using `--connect` or `--accept`, and specify `--discovery` when needed. Use `--cookie-env VAR` or set a 16–512 byte UTF-8 session credential with `setcookie`.

## Scripts, checking, and limits

```powershell
Get-Content -Raw examples/shell/session.txt | cel shell --json
Get-Content -Raw examples/shell/session.txt | cel shell --check --json
```

JSON mode includes events and request IDs, and captures program prints under `stdout`. Check mode retains symbols for later submissions while checking syntax, types, and compilation. `--timeout-ms N` sets a submission deadline, default 30 seconds. Source input and accumulated state have size budgets. `--io-root DIR` sets the file root and `--no-io` disables file and network effects while allowing the corresponding modules and types to load.

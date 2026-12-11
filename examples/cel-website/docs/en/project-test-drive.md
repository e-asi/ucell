# Build and test a request budget from an empty project

A request has 100 milliseconds to finish. It spends 25 ms in a queue and another 50 ms doing work. How much time can the next stage use? You will implement the rule in a Cel module, watch a boundary test fail, fix it, and compare the source program with its packaged version.

## Create the project and define the boundary

With `cel` on your path, run these commands in a writable directory. The remaining paths are relative to `budget_lab`.

```sh
cel new budget_lab
cd budget_lab
```

The generated `cel.config` names the application `budget_lab`, sets `main` as the entry module, and selects `src` and `dist` as the source and distribution directories. You can leave the generated `src/math.cer` in place. Replace only `src/main.cer` and add the budget module and its tests.

Decide what callers can rely on. While time remains, return `Some(milliseconds_left)`. At or beyond the deadline, return `None` so the caller can skip the next stage. Queuing and execution draw from the same budget. The caller supplies measured durations and the module decides what remains.

## Write the first version of the module

Create `src/budget.cer`. **Keep the strict `>` comparison** for now so you can see which input exposes the mistake.

```cel
module budget.
export [remaining/2, after_work/3].

remaining(limit_ms: u64, elapsed_ms: u64): Option<u64> ->
    if elapsed_ms > limit_ms -> None;
       _ -> Some(limit_ms - elapsed_ms)
    end.

after_work(limit_ms: u64, queued_ms: u64, work_ms: u64): Option<u64> ->
    case remaining(limit_ms, queued_ms) of
        Some(left) -> remaining(left, work_ms);
        None -> None
    end.
```

`remaining/2` compares the durations before doing unsigned subtraction. `after_work/3` deducts the queue time first and passes the remainder to the work stage. This avoids adding the two durations and allows an early return when the queue has consumed the budget.

Replace `src/main.cer` with the following entry point. Code in another module reaches the budget rule through its exported function.

```cel
module main.

main(): Option<u64> ->
    budget:after_work(100, 25, 50).
```

## Catch the boundary error with a failing test

Create a `tests` directory and save the following as `tests/budget_test.cer`. Each zero-argument `test_*` function is a separate test case. The public standard-library function `test:assert_eq` includes actual and expected values in the failure message.

```cel
test_time_left(): Result<bool, String> ->
    test:assert_eq(budget:after_work(100, 25, 50), Some(25), "remaining after both phases").

test_exact_boundary(): Result<bool, String> ->
    test:assert_eq(budget:remaining(100, 100), None, "the deadline is exclusive").

test_queue_expired(): Result<bool, String> ->
    test:assert_eq(budget:after_work(100, 110, 0), None, "queue consumed the budget").

test_work_expired(): Result<bool, String> ->
    test:assert_eq(budget:after_work(100, 70, 35), None, "work consumed the remainder").
```

```sh
cel test . --no-io --filter exact_boundary --json
```

Expect `failed: 1` and `filtered: 3`, with `actual=Some(0) expected=None` in the error. The difference matters to a caller that starts another operation whenever it sees `Some`. That caller would start work with zero time left.

In `src/budget.cer`, change `elapsed_ms > limit_ms` to `elapsed_ms >= limit_ms`. Now check the project and run the whole suite.

```sh
cel check . --json
cel test . --no-io --json
```

The check should report `ok: true` and empty `diagnostics`. The suite should report `passed: 4`, `failed: 0`, and `filtered: 0`. The last count will catch a test filter accidentally left in place.

## Verify the portable package through the same entry point

```sh
cel run-project . main --json
cel pack . --json
cel run dist/budget_lab.cpl --json
```

Compare `result` from the first and third commands. Both should have type `Option<u64>` and a value containing `"variant":"Some"` and `"value":"25"`. The empty `stdout` is expected because the entry point returns a language value. The resulting `.cpl` runs on a Cel VM.

Change the entry point to `budget:after_work(100, 25, 75)` and run it from source. It should now return `None`. Until you pack again, the old `.cpl` should still return `Some(25)`. This last check makes a stale deployment artifact easy to recognize.

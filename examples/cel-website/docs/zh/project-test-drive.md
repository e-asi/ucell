# 从空项目做出可测试的请求预算

一笔请求最多可以花 100 毫秒。它在队列里等了 25 毫秒，业务处理又花了 50 毫秒，还能给下一步多少时间？这个小项目把答案做成一个独立的 Cel 模块。你会先看到一个边界测试失败，再修正它，最后用同一份输入对照源码和打包产物。

## 创建工程，确定边界

准备可从终端运行的 `cel`，在可写目录中执行下面两条命令。后续路径都相对 `budget_lab`。

```sh
cel new budget_lab
cd budget_lab
```

模板的 `cel.config` 已将应用命名为 `budget_lab`，入口模块是 `main`，源码目录是 `src`，交付目录是 `dist`。可以保留模板里的 `src/math.cer`。我们只替换 `src/main.cer`，新增业务模块和测试文件。

先确定调用方能依赖的约定。只要还剩时间，就返回 `Some(剩余毫秒)`。刚好到期和超时都返回 `None`，调用方可以据此跳过下一步。排队与执行消耗同一份预算。传进来的数字是已测得的耗时，这个模块只负责判断。

## 写出第一版业务模块

新建 `src/budget.cer`，先**保留**下面的 `>`。我们要观察它在哪一种输入上出错。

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

`remaining/2` 在做无符号减法之前比较耗时。`after_work/3` 先扣排队时间，再把余额交给业务阶段。两段耗时无需先相加，排队已经耗尽预算时也可以立即结束。

将 `src/main.cer` 的内容替换成下面的入口。另一个模块只通过导出的函数调用预算规则。

```cel
module main.

main(): Option<u64> ->
    budget:after_work(100, 25, 50).
```

## 用一个失败用例找出差一毫秒的问题

新建 `tests` 目录，再将以下内容保存为 `tests/budget_test.cer`。每个零参数 `test_*` 函数都是一个独立用例。公共标准库的 `test:assert_eq` 会把实际值和期望值写进失败消息。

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

报告应为 `failed: 1`、`filtered: 3`，错误里包含 `actual=Some(0) expected=None`。这个差别影响控制流。调用方匹配到 `Some` 时可能启动下一步，哪怕可用时间已经是零。

将 `src/budget.cer` 中的 `elapsed_ms > limit_ms` 改为 `elapsed_ms >= limit_ms`。再运行整个项目的检查和全部用例。

```sh
cel check . --json
cel test . --no-io --json
```

检查报告应有 `ok: true` 和空的 `diagnostics`。测试报告应有 `passed: 4`、`failed: 0`、`filtered: 0`。最后一个数可以帮你发现忘记去掉过滤条件的情况。

## 用同一个入口验收便携包

```sh
cel run-project . main --json
cel pack . --json
cel run dist/budget_lab.cpl --json
```

对照第一条和第三条命令的 `result`。两者的 `type` 都是 `Option<u64>`，`value` 都含有 `"variant":"Some"` 和 `"value":"25"`。`stdout` 为空是预期行为，入口直接返回语言值。交付物是可由 Cel VM 运行的 `.cpl` 文件。

把入口改成 `budget:after_work(100, 25, 75)` 后再运行源码，结果应变为 `None`。重新打包之前，原来的 `.cpl` 仍会返回 `Some(25)`。这一步可以发现部署时误用旧产物的问题。

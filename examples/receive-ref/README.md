# Ref 关联与选择性接收

可以把回复和超时写成同一个表达式。

```cer
double(worker: ActorRef<Worker>): Result<i64, String> ->
    reference = request(worker, Worker::Double(21)),
    receive reference of
        value -> Ok(value)
    after 1000 ->
        Err("worker timed out")
    end.
```

`of` 后的名字绑定回复载荷，也可以写多个模式分支及 `when` 守卫。`after` 的值是毫秒数，超时分支在等待期限到达时执行。可以在无守卫的变量或 `_` 兜底后追加 `Err(reason) -> …` 来本地处理请求失败。省略该分支时按 `?` 传播。各分支的值类型要兼容。[回复模式与守卫](../../docs/language/语言参考.md#回复模式与守卫)

直接来自 `request`、`remote_request` 或 `try_request(...)?` 的 Ref 可以省略回复选择器。编译器也能沿着同一函数里未重新赋值的局部别名找到原请求。Ref 来自函数参数、`make_ref()` 或可被重新赋值的变量时，写成 `receive reference, Worker::Double of …`。

```text
cel run examples/receive-ref/clauses.cer --json
```

[clauses.cer](clauses.cer) 演示 Client Actor 先做一次零毫秒接收，再等待同一 Ref 的迟到回复。

[guards.cer](guards.cer) 演示对 `Option<i64>` 回复跳过未命中的模式，并在第一个守卫失败后执行下一条回复分支。运行 `cel run-project examples/receive-ref guards --json` 查看结果 `42`。[在 Shell 中运行](../../docs/guide/Shell.md#接收本地-actor-回复)

这里的 `Ref` 标识一次关联；消息种类或回复类型单独表示。

```cer
read_double(worker: ActorRef<Worker>): Result<Option<i64>, String> ->
    reference = request(worker, Worker::Double(10)),
    receive(reference, Worker::Double, 1000).
```

`request` 提交请求后返回一个新 Ref，回复进入调用者的 Ref 邮箱。`receive` 等待这个 Ref；第二个参数是静态回复类型，不是关联 ID。返回 `Result<Option<T>,String>`：有回复为 `Ok(Some(value))`，超时为 `Ok(None)`，业务执行失败为 `Err(reason)`。目标 Handler 需要返回值，单向消息用 `send`。

`make_ref()` 也可单独创建 Ref，`ref_eq(a,b)` 比较身份。`post(receiver,ref,Actor::Handler(value))` 把一个带 Ref 的值放入指定 Actor 的回复邮箱，不调用该 Handler；该选择器仅提供收发双方一致的载荷类型。`post.cer` 演示同一个 Ref 连续投递 7、8，再按 FIFO 接收。`timeout.cer` 演示第一次超时后，稍后仍能接收原 Ref 的回复。

这些源码使用隐式挂起，入口和普通 helper 的挂起属性由编译器传播。

```text
cel run examples/receive-ref/main.cer --check --json
cel run examples/receive-ref/post.cer --check --json
cel run examples/receive-ref/timeout.cer --check --json
cargo run -p cel-eval --example receive_ref_check --locked
```

这里的 `receive` 按显式 Ref 和回复类型接收。详细语义见[说明](../../docs/language/Ref与选择性接收.md)。

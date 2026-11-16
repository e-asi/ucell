# Ref 关联与选择性接收

这里的 `Ref` 标识一次关联；消息种类或回复类型单独表示。

```text
let worker=spawn(Worker);
let reference=request(worker,Worker::Double(10));
let result=receive(reference,Worker::Double,1000);
```

`request` 提交请求后返回一个新 Ref，回复进入调用者的 Ref 邮箱。`receive` 等待这个 Ref；第二个参数是静态回复类型，不是关联 ID。返回 `Result<Option<T>,String>`：有回复为 `Ok(Some(value))`，超时为 `Ok(None)`，业务执行失败为 `Err(reason)`。目标 Handler 需要返回值，单向消息用 `send`。

`make_ref()` 也可单独创建 Ref，`ref_eq(a,b)` 比较身份。`post(receiver,ref,Actor::Handler(value))` 把一个带 Ref 的值放入指定 Actor 的回复邮箱，不调用该 Handler；该选择器仅提供收发双方一致的载荷类型。`post.cer` 演示同一个 Ref 连续投递 7、8，再按 FIFO 接收。`timeout.cer` 演示第一次超时后，稍后仍能接收原 Ref 的回复。

这些源码不需要写 await 或 async；入口和普通 helper 的挂起属性由编译器传播。当前可挂起操作仍需处于独立语句、let 或 return 的直接值位置，不能嵌入任意表达式。

```text
ucell run examples/receive-ref/main.cer --check --json
ucell run examples/receive-ref/post.cer --check --json
ucell run examples/receive-ref/timeout.cer --check --json
cargo run -p ucell-eval --example receive_ref_check --locked
```

本批仅编译与静态检查，未执行 Actor、Ref 分配或定时等待。旧 await 后端仍为迁移兼容保留；任意 Erlang 模式接收、源语言多 Ref 选择、Shell、原生及远程 Ref 尚未接通。详细语义与边界见[说明](../../docs/Ref与选择性接收.md)。

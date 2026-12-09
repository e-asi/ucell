# Actor、消息与监督

## 一个有状态的 Actor

以下文件可独立保存为 `counter.cer`。在 `Add` 完成后读取同一实例的状态。

```cer
actor Counter {
    state { total: i64 = 0 }

    Add(value: i64): i64 ->
        state.total += value,
        state.total.

    Get(): i64 -> state.total.
}

main(): Result<i64, String> ->
    counter = spawn(Counter),
    reply = request(counter, Counter::Add(42)),
    result: Result<i64, String> = receive reply of
        value -> Ok(value);
        Err(reason) -> Err(reason)
    after 1000 ->
        cancel_request(reply),
        Err("timed out")
    end,
    stop(counter, Counter),
    result.
```

```powershell
cel run counter.cer --json
cel run counter.cer --actor Counter --handler Add --arg 42 --json
@('Add(20)', 'Add(22)', 'Get()', ':stop') | cel serve counter.cer --actor Counter
```

普通 `run` 执行 `main`，结果含业务 `Ok(42))。单次 Handler 调用直接得到 42，每次创建新状态。`serve` 的三次业务回复依次为 20、42、42，状态在行之间保留。类型、语法和初始化限制见[语言参考](../language/语言参考.md#actor消息与回复)。

## 选择发信方式

| 想要的行为 | 操作 | 调用方职责 |
| --- | --- | --- |
| 投递单向消息 | `send(target, Actor::Handler(args))` | 发送完成只代表投递路径的结果。业务完成由额外确认或业务状态验证。 |
| 提交并等待 | `call(target, Actor::Handler(args))` | 直接等待本次结果，遵守调用的期限、取消与错误类型。 |
| 先提交、稍后定向接收 | `request(...)`，再用 `receive ... of` | 保留返回的 Ref。需要批量并发时可先提交多条，用 `select` 查最先就绪。 |
| 查询接收结果 | `receive(ref, Actor::Handler, timeout_ms)` | 底层用 `Result<Option<T>, String>` 区分回复、等待超时、失败。 |
| 取消未完成请求 | `cancel_request(ref)` | 在等待超时后按业务需要执行。取消与正常提交竞争，应用应处理请求已完成的情况。 |
| 用点式语法调用 | `target.Handler(...)` 等 | 从 Actor 类型和消息声明确定目标，具体调用形态见语言参考。 |

选择性接收匹配请求身份，不需要消费其他 Ref 的回复。Ref 来自可追溯的原请求时，编译器可推断回复选择器。来源未知或跨函数传入的普通 Ref 使用显式 `Actor::Handler` 选择器。超时后迟到回复可能仍可接收。关闭请求、撤销等待、Actor 退出和业务副作用提交是不同事件。[Ref 规则](../language/Ref与选择性接收.md)

## 状态、共享与错误

Actor 通过 `state.field` 访问本地私有状态。一个普通回合完成后提交状态。返回业务 `Err` 属于正常语言返回。除零、断言、资源超限、运行取消等导致回合失败时，候选状态丢弃。外部效果已经发生时，应用用幂等键、版本检查或对账控制重试。

用消息把修改集中到 Actor。多个 Actor 需要共享可查询数据时，可选共享表及条件更新。只共享标量用原子量，同一回合的排他访问用受管锁。句柄按运行域和所有者校验。资源生命周期和消息载荷规则见[标准库约定](../api/使用约定.md)与[内存设计](../architecture/runtime-design.md#值所有权与资源)。

## 监督和停机

Actor 退出可被监视，链接可按安装的退出策略传递故障。监督关系保存子规格并按策略决定是否重启。常见策略按单个子实例、整组或受影响的后继实例处理，重启频率和时间窗口用于限定反复失败。应用先配置必要依赖与初始化，再对外公开准备完成的实例。重启是建立新实例，调用方应按自己的服务发现规则重新取得引用。

服务停机时先关闭新业务准入及监听，处理尚可完成的请求，排空后收回资源并停止工作者。监督进入 drain 后停止按旧策略创建新子实例。服务内长期连接由控制流程所有，短请求持有的句柄随其作用域清理。

| 可运行示例 | 要验证的行为 |
| --- | --- |
| [本地生命周期](../../examples/actor-lifecycle/README.md) | 创建、监视与退出，监督关系的变化。 |
| [Ref 与超时](../../examples/receive-ref/README.md) | 重叠请求、选择性回复、超时和晚到。 |
| [受监督连接池](../../examples/supervised-pool/README.md) | 有限容量、租约、故障重建、空闲回收和排空。 |
| [HTTP 参考服务](../../examples/http-service/README.md) | 请求作用域、Worker 监督、业务状态及优雅停机。 |

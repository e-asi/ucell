# Actor 生命周期示例

启动增量：[startup.cer](startup.cer) 和 [startup-io.cer](startup-io.cer) 展示启动 Handler、就绪/拒绝、名字发布、退避恢复和显式授权 I/O；仅编译/静态检查。接口与预算边界见[启动回调与重启退避](../../docs/architecture/runtime/Actor启动回调与重启退避.md)。

2026-11-13：新增 [groups.cer](groups.cer)，使用普通 on、隐式挂起及 Ref/receive，覆盖组策略、组额度、显式停止/重启、状态与信息查询。只通过编译/静态检查，见[组监督说明](../../docs/architecture/runtime/Actor组监督与子实例管理.md)；下文单子 one-for-one 是首批接口记录。

源码和静态检查，尚未执行示例、服务或重启。语义及限制见[生命周期、监视与监督](../../docs/architecture/runtime/Actor生命周期监视与监督.md)。

- `monitor.cer`：Observer 的 Normal/Fault/CancelWatch/Linked/Unlinked/Missing 展示监视、单次 down、取消监视、异常链接传播和失效引用监视。
- `supervisor.cer`：Gateway 将 ChildRef 保存在状态中，Create 选择 permanent/transient/temporary；Crash 通过 send 触发子错误并用 down 收集原因，Add 获取当前代实例，Stop 停止实例，Remove 取消监督。
- `registry.cer`：Registry 保存创建的 Worker 引用，Create 注册名字，Find 返回 Option<ActorRef>，Add 按创建索引调用，Remove 注销并停止。重复 Create 名字返回 false；新建的未注册实例仍保存在 workers 中并占用容量，可用索引 Remove。
- `trap-exit.cer`：Observer 启用 trap_exit，捕获链接对象的异常和正常退出，用 receive_exit 取得 ActorExitSignal 或其 reason 字段，然后恢复原开关。

使用示意（本批未运行）：

```text
ucell serve examples/actor-lifecycle/supervisor.cer --actor Gateway
```

```text
Create("transient")
Add(0,5)
Crash(0)
:info
Add(0,2)
Remove(0)
:quit
```

Crash 的业务回复为 ActorExit::Failed；自动重启的新实例从默认状态开始。ChildRef 保留子规格，旧 ActorRef 失效；不会恢复旧状态或自动重发消息。重启次数达到窗口额度后，下一次需重启的退出会关闭父监督者。

只编译、不启动 VM：

```text
ucellc serve examples/actor-lifecycle/monitor.cer --actor Observer --check --request 'Normal()' --request 'Fault()' --request 'CancelWatch()' --request 'Linked()' --request 'Unlinked()' --request 'Missing()'
ucellc serve examples/actor-lifecycle/supervisor.cer --actor Gateway --check --request 'Create("transient")' --request 'Add(0,5)' --request 'Crash(0)' --request 'Stop(0)' --request 'Remove(0)'
ucellc serve examples/actor-lifecycle/registry.cer --actor Registry --check --request 'Create("counter")' --request 'Find("counter")' --request 'Add(0,5)' --request 'Remove(0,"counter")'
ucellc serve examples/actor-lifecycle/trap-exit.cer --actor Observer --check --request 'Abnormal()' --request 'Normal()' --request 'Reason()'
cargo check -p ucell-eval --examples --locked
```

Rust 嵌入示例：`src/ucell-eval/examples/actor_lifecycle.rs`。首批提供本地监视、可捕获的链接退出、单子 one-for-one 和组内名字；组监督策略、通用 receive、远程信号、启动回调和运行验收继续推进。

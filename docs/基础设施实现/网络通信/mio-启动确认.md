# 已确认的 Mio 监听器激活

`ReadHandle::start_accepting_confirmed` 返回一个 `StartReceipt`。反应器只在**内核事件注册表成功注册监听器 READABLE 关注之后**才发出确认。注册调用失败会返回给调用方并停止 worker。

`ActorWireServer` 使用该回执，并在确认激活之后才从 `bind` 返回，且带有有限的宿主侧超时。这收紧了既有的“启动即暂停两阶段发布”协议：先发布路由与重试句柄；再确认 OS 监听器注册；只有之后 `bind` 才报告服务就绪。

先前的即发即忘式 `start_accepting` 仍对低层调用方可用。**绝不要**在 Actor 调度 worker 上等待该回执。存在仅源码回归，未执行。

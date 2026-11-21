# 热 Actor 回复需要显式的跨版本响应迁移

默认的 `bind_versioned_routed` 现在携带一个空的转换注册表。若 Actor 的执行 schema 与请求相同，身份结果合法。若执行版本**不同**，宿主**必须**通过 `bind_versioned_routed_with_responses` 注册响应适配器。

实际执行版本在迁移互斥锁下、于 Actor 的状态事务期间捕获。回复回调在序列化 `UCELRPLY` 之前，使用 `WireResponseRegistry` 把实际 `execution_version` 转换为请求的 `client_version`。缺少适配器会返回 Unavailable/Null；转换器失败或 panic 产生 GuestFailure/Null，绝不会把成功的 Value 错误重标。

在线 V1→V2 测试为稳定的标量结果注册了一个显式的 V2→V1 身份转换器。结构化响应变更需要真正类型感知的转换器；所有测试仍为**仅源码**。

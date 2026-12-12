# Actor 与服务开发

| 任务 | 从这里开始 |
| --- | --- |
| 管理本地状态，调用另一个 Actor | [创建、消息与状态提交](actor.md) |
| 按 Ref 等回复，处理取消或迟到结果 | [Ref 与选择性接收](../language/Ref与选择性接收.md) |
| 用监督树重启故障 Worker | [监督和停机](actor.md#监督和停机) · [监督连接池示例](../../examples/supervised-pool/README.md) |
| 构建 TCP、TLS 和 HTTP 服务 | [网络服务与节点](network.md) |
| 使用共享表、锁、原子量和进程字典 | [标准库资源约定](../api/使用约定.md#共享状态与资源) |
| 启动两端节点、验证发现和远程调用 | [分布式节点](network.md#分布式节点) |
| 给现有服务签名升级 | [发布与热更新](../deployment/hot-update.md) |

先用 `serve` 验证单个 Actor 的状态变更，再用项目入口组织多个 Actor 和服务资源。需要对外连接或维护长期监听时，明确服务入口、控制 Handler、业务请求期限、连接和关闭顺序。

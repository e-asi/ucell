# 服务 Shared 跨 Actor 自动回收（2026-11-16）

继续 .cer 完整服务主线，普通 fn/on、request/receive 和隐式挂起保持。本批没有扩展业务管理或发布工具，没有跑性能基准或全量测试。

## 已落地

- 普通 run/eval/run-project、本地常驻 serve 复用本地控制线程进行 Shared 图追踪。只回收生成的 cell Actor，普通 Actor 生命周期保持原语义。
- 根覆盖已提交状态、排队参数、SSA 寄存器、同步 helper 栈、异步父帧/carry、操作交接、可达 Ref 回复和宿主回复保留。监督启动/重启参数也作为根，停止后可重启，移除条目才释放相关参数。
- 参数准入、回复发布、Ref 邮箱、receive/post、取消/退出之间接上能力保留。Shared 和 Ref 联合标记，清理不可再接收的回复及无根 cell/Ref 循环，保留 FIFO、迟到回复和活跃引用。
- 长期运行回合按实际执行帧追踪，不将曾创建的全部 cell 保留到回合返回。通常跳过忙执行片，持续争用后在片边界建立一致快照；不等待整组 I/O/计时器结束。
- 失败、业务 Err、取消、超时后，未逃逸 cell 清理，已提交的跨 Actor 别名/写入保持；explicit close 仍使所有别名失效，运行域结束统一关闭。回收归还 Actor 容量。
- Service/resident 暴露缓存 Shared 资源计数。Rust Call 和 ReplyReceiver 持有回复保留；长期保留解码能力可取得 Lease。
- 原生计算段继续使用宿主类型化帧追踪；发布封口期间暂停回收，新 Catalog 启用 Shared 时在重新准入前登记保留。

## 定向验证

`cargo build -p ucell -p ucellc --locked --offline` 通过；本批没有修改 Cargo 依赖声明或 Cargo.lock。保留已有 ucell-net 未使用方法警告。

| 范围 | 数量 | 结果 |
| --- | ---: | --- |
| 新普通服务：状态别名/创建者退出、故障/业务 Err/超时、取消恢复、排队回复/取消、Ref 循环、活跃回合 150 个 cell、闭包嵌套资源、宿主 Lease/receiver、启用回收后的 Ref FIFO/超时、监督参数/重启/移除 | 10 | 通过 |
| 既有匿名/Shared 功能 | 6 | 通过 |
| 既有 Shell Shared | 9 | 通过 |
| 既有 Actor 帧与升级 | 3 | 通过 |
| 首次引入 Shared 的 Catalog 切换 | 1 | 通过 |
| 邮箱 tag/claim/commit 索引 | 1 | 通过 |

30 项库级定向通过。新脚本同源受管/LLVM 原生各八次常驻请求，创建者退出、两个状态别名、最后持有者停止、错误恢复，以及同一回合自动释放 140 个 cell 均通过；数量超过组内容量，用于验证资源回收，不测量吞吐。原生实际执行且 fallback=false。旧匿名/Shared 五个 CLI 场景回归通过，共七个 CLI 场景。

精确 live/created/collected、在其他 Actor 长期等待期间收集、Ref 循环和启动模板由库级断言验证。CLI 返回值不替代资源计数断言。[接口说明](../architecture/services/服务Shared跨Actor自动回收.md)、[示例](../../examples/select-service/shared_auto.cer)、[验证目录](服务Shared跨Actor自动回收验证-2026-11-16/manifest.json)。

## 当前边界

自动回收面向本地带 Catalog 的服务组；Shell 使用既有会话根，独立手动驱动的 async_actor::Actor 无收集线程。回收在安全点异步发生，保守 SSA 槽可延迟到覆盖/分段清理时释放；不等于宿主 RSS 马上下降。Rust 宿主长期保留能力需要保留 Lease，单纯复制 Value 或输出 JSON 不代替 Lease。

具体 Shared 载荷、现有逻辑预算与 Actor 容量保持。跨节点 Shared、泛型载荷、共享内存实现、原生 Shell 及完整跨版本/节点能力 ABI 仍待开发。完整 1.0 尚未完成。

# select 隐式挂起与常驻原生 Actor（2026-11-15）

按用户指定的 request/receive 方向修正前批 select：源码不再要求 async/await。继续原生 Actor 服务能力，补有界输出与本地常驻入口。无性能基准、全量测试。

## 本批功能

- select(refs, timeout_ms) 在原 Actor 邮箱中选择 Ref，仅返回就绪下标，不领取回复、不取消请求；随后 receive 取对应结果。未选中及超时后请求保持可接收。
- 函数分支便利形式接受普通 fn、隐式挂起及同步分支。标准库挂起沿普通 helper 链传播，动态入口识别 select 和标准库效果，不要求入口关键字。
- 不把已有 Ref 的 receive 放进其他任务 Actor；错误的直接 receive 分支会提示先按 Ref 选择。旧显式语法和 call 便利分支保留兼容，当前应用示例均用 request/receive。
- .cer 主程序、协议模块、Session、原生检查源码和新增常驻示例全部不含显式 async/await。内部续延保持原表示，不改变运行票据/所有权契约。
- 原生 print/print_i64/print_u64/print_bool 接到宿主有界捕获。UTF-8/NUL、整数边界与 bool 0/1 格式保持，计入输出/共享预算、内存及计算量，不污染 NDJSON 协议。
- 本地 serve 支持 --native-segments；Actor 目录构建一次 DLL，根与子 Actor 共用原生引擎，后续请求保留 Owned 状态并重新建立预算。check-only 不构建/写目录；原生节点/热更新等范围外明确拒绝。

## 定向结果

| 检查 | 结果 |
| --- | --- |
| cargo build -p ucell -p ucellc --locked --offline | 通过，保留既有 Windows 增量缓存锁清理警告 |
| ucell-eval：select_、operation_wait_、cer_service_ | 12 项通过，其中 select 7 项；覆盖普通/同步/传递调用、Ref 保留、旧语法、Owned/取消与 I/O 回归 |
| 既有 resident 首执行段与长/挂起处理 | 1 项通过 |
| ucell-value-runtime：native_ | 4 项通过 |
| select-service/smoke.cjs | 同一无显式标记源码的受管/原生 TCP 服务通过：分片 JSON、半包超时、资源移交、Ref 选择/接收与捕获输出 |
| select-service/native-check.cjs | 六组通过：Owned/错误恢复、fuel、深度、静态无目录、UTF-8/NUL/数字输出、跨挂起输出额度 |
| select-service/resident-check.cjs | 受管/原生各六请求通过：Owned 状态、子 Actor request/receive、输出超额后继续服务；原生只生成一个 DLL，check-only 无目录 |
| native-codecs 与 supervised-pool 旧示例 | 21 值接口原生/受管/多文件及错误返回通过；连接池接受/关闭各 5 连接，idle/监督/超时换连接/排空通过 |

共 17 项库级定向与有限 CLI/真实 TCP 场景，没有性能结论。原生成功场景均检查 executions>0、fallback=false。新版输出 ABI 使用 begin_v2，避免与旧配套值库静默混用。

源码/日志/场景与哈希：[本批清单](select隐式挂起与常驻原生Actor验证-2026-11-15/manifest.json)。依赖锁无新增变更，libc 0.2.191、syn 2.0.119/3.0.9、libloading 0.8.9 保持。

## 当前边界

Ref 选择不自动取消；函数任务便利形式自动清理未胜出任务。便利分支具体同类型，异构用 enum，泛型工作经具体包装。任务上下文独立，取消不撤销外部副作用，取消流读写可能关闭连接。

原生目前 Windows x64，宿主继续管理异步帧/调度/状态/I/O；默认段 fuel 16,384，段内可恢复 PC、公平让出、完整 Guest ABI、serve-node/Shell 与原生热更新仍待开发。Linux/跨机、长稳、内存工具、性能及全量验收继续后置，完整 1.0 未完成。

下一步围绕常驻服务推进原生可恢复执行/公平调度与剩余挂起表达式能力，不恢复显式 async/await 要求，不扩展专用发布工具。[使用与接口](../../examples/select-service/README.md)、[实现边界](../architecture/services/通用select与原生Actor异步执行段.md)。

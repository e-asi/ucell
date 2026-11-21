# Shell Shared 后端与资源清理（2026-11-16）

继续围绕 .cer 完整服务开发，普通 fn/on、request/receive 和隐式挂起保持。本批不扩展发布工具，无性能基准或全量测试。

## 已完成

- Shell 的 Shared 不再拒绝执行：源类型恢复、Fn 配方、Shared 展开、私有 Actor 计划、分段执行和持久 VM 后端接通。复用真实 cell Actor 和类型协议，限制为生成的 Shared 操作，普通 Shell 不开放任意 Actor/I/O。
- 从提交绑定、闭包环境、容器和 cell 内容追踪能力图；:drop 保留仍被其他根引用的 cell，最后根消失回收。运行故障、取消、超时、燃料/容量失败清理新建孤立资源及待收回复；reset/会话结束关闭后端。
- 关闭使所有别名失效；Owned get/swap 保留快照语义。Shared 写入独立提交，外层命令失败不撤回已完成写入，也不会误删从原有 cell 可达的新资源。
- cell 状态和待收回复纳入逻辑内存，cell 执行计入提交 fuel；真实 Ref 关联、精确签名核对和结果校验保持。64 个 cell / 128 个回复有界，--check 不启动 VM。
- 模块 reload 保留 cell 和捕获值；不兼容载荷结构拒绝替换。匿名代码只剩 cell 内容引用时仍保留。
- 修复 `close_counter(counter?)`：传播展开保留无返回值挂起调用的表达式形式，不再生成无意义的 unit 绑定。同源受管/LLVM 原生验证。

## 定向验证

`cargo build -p ucell -p ucellc --locked --offline` 通过。本批没有修改依赖声明或 Cargo.lock；已有 ucell-net 未使用方法警告保留。

| 范围 | 数量 | 结果 |
| --- | ---: | --- |
| Shell Shared：跨命令/别名、关闭快照/reset、故障清理、嵌套资源/函数载荷、check、超时取消/fuel、载荷替换、模块 reload、容量恢复 | 9 | 通过 |
| 既有匿名/Shared 功能 | 6 | 通过 |
| 既有闭包/泛型/Shell | 7 | 通过 |
| 分段执行器：外部效果签名、无宿主拒绝、预算/控制流等 | 10 | 通过 |

32 项库级定向通过。新增脚本四场景：共享模块生命周期同源受管/原生，以及 Shell 执行/检查各十请求；原生实际执行且 fallback=false。旧匿名/Shared 五场景回归通过，共九个 CLI 场景。完整 Shell 资源数量、孤立资源清理和 check 零创建由库级断言验证，不以 CLI 输出推断。

[接口与边界](../architecture/runtime/ShellShared后端与资源清理.md)、[验证摘要](ShellShared后端与资源清理验证-2026-11-16/manifest.json)。

## 保留边界

自动根图清理目前只用于 Shell。普通 run/serve 中 Shared 仍为显式服务资源，调用 close 或运行域退出清理；跨 Actor 状态、在途任务和外部回复的自动回收尚未接通。具体载荷、Actor 容量与逻辑预算保持，泛型 Shared<T>、共享内存实现、原生 Shell 以及跨 VM/节点/热更新兼容继续后续开发。完整 1.0 未完成。

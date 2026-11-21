# 通用 select 与原生 Actor/async 执行段（2026-11-15）

按 `.cer` 完整服务主线开发通用 await 组合，并把 Owned async 分段接到真实 LLVM 机器码。未跑性能基准或全量测试。

## 已接入

- `await select(...)`：具体 async/标准库/Actor 调用、同类型返回与 enum 包装、嵌套和 unit、正常所有权检查。
- 作用域任务随调用帧退出清理，取消关联 Ref、隔离晚结果；父 Actor 不退出也能清理取消任务。胜出任务的新 socket/监听器移交给调用者，丢失发布时关闭资源。
- `--native-segments DIR`：一次性 run/run-project/async eval 编译、加载 LLVM 计算段。普通 helper、Owned 值、JSON、Actor 状态与跨 await 接通；显式启用后没有 MIR 回退。
- 原生恢复状态 ABI、分配和嵌套所有权清理、计算/取消/期限/内存/深度检查。按程序/函数/分段隔离符号，使用独立模块生命周期。
- [多文件服务](../../examples/select-service/README.md)：监听器创建 select、读帧/超时 select、JSON 解析、状态保存与长度帧回复。

## 定向结果

| 检查 | 结果 |
| --- | --- |
| `cargo build -p ucell -p ucellc --locked --offline` | 通过；既有 Windows 增量缓存锁清理警告，不影响构建 |
| `cargo test -p ucell-eval --lib --locked --offline -- await_select_ operation_wait_ cer_service_` | 9 项通过，包含四项 select、新旧超时/资源路径 |
| `cargo test -p ucell-value-runtime --lib --locked --offline -- native_` | 4 项通过，含嵌套 Owned 桥接、非法切片布局拒绝及旧 codec ABI |
| select-service/smoke.cjs | 同源码受管/原生两场景通过，分片帧、半包超时、Json 状态、胜出资源移交、端口释放 |
| select-service/native-check.cjs | Owned/请求错误后的继续执行、内存拒绝、fuel、深度、print 静态拒绝/无输出目录，四组通过 |
| native-codecs/smoke.cjs | 21 接口同步原生/受管及多文件链接、错误返回通过 |
| supervised-pool/smoke.cjs | 旧池租约、idle、重建、超时换连接和排空通过，接受/关闭各 5 连接 |

成功原生场景的 usage.json 均有 executions>0 且 fallback=false。新原生桥接的切片长度校验按实际布局容量，避免只用元素数常量读取越界；相关定向项通过后才收口。未使用测试通过替代完整内存工具验收。

验证目录：[源码快照与清单](通用select与原生Actor异步执行段验证-2026-11-15/manifest.json)。本批 Cargo.lock 仅给现有 VM 包增加本地 value-runtime 和已经锁定的 libloading 引用；外部 libc 0.2.191、syn 3.0.9 保持。

## 保留边界

select 每支必须有具体相同返回类型，复杂/泛型工作通过 async 包装函数；任务上下文独立，取消不撤销外部副作用，取消流读写可能关闭流。

原生目前只开放 Windows x64 和一次性命令；宿主仍负责调度、异步帧、消息、状态事务与 I/O。段内不能保存 PC 让出，默认每段 16,384 fuel，暂不支持 print。持久 serve/Shell、原生热更新/Guest ABI、原生可恢复 PC 和输出捕获继续开发。Linux/跨机、长稳、性能和内存工具集中验收仍后置。完整 1.0 未完成。

下一步围绕同一服务继续补原生段可恢复执行与输出捕获、`?` 跨挂起及服务所需协议/配置能力，不扩展发布工具。[接口与实现边界](../architecture/services/通用select与原生Actor异步执行段.md)。

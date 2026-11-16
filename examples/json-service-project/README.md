# 多文件 .cer Actor JSON 服务

```powershell
cargo build -p ucell --locked --offline
target/debug/ucell.exe run-project examples/json-service-project app --allow-io --timeout-ms 60000 --json
```

默认监听 `127.0.0.1:4051`，四字节大端长度帧，请求 `{"add":2,"echo":["你好",true]}` 返回 `{"echo":["你好",true],"total":2}`。使用[现有客户端](../json-service/README.md)连接；启动端口、连接数和行协议选项目前在 `app.cer` 中配置，尚未接进程启动参数。

后续[服务生命周期示例](../service-lifecycle/README.md)已接入启动参数、socket 控制权转移和停机排空；本目录保留此前五模块版本，便于对照。

| 模块 | 职责 |
| --- | --- |
| app | async main，启动 Server |
| service.server | 监听、创建两个 Worker、等待完成与关闭 |
| service.worker | accept、可靠帧循环、调用协议函数 |
| protocol.json | UTF-8/JSON 校验、调用 Counter、编码响应 |
| domain.counter | 持有累计数与最后一次 Json 请求 |

Actor 引用可跨函数参数、容器和消息传递；支持 `ActorRef<domain::counter::Counter>`、`spawn(domain::counter::Counter)`、`domain::counter::Counter::Add(...)`。未限定名称按本模块、直接导入解析；同名导入产生歧义，须显式限定。文件模块名、路径约束、循环导入和保留名检查保持。

实际网络功能检查：

```powershell
node examples/json-service-project/smoke.cjs target/json-service-project-check
```

脚本复用单文件服务的同一组请求，以临时端口/有限连接运行两种协议，验证分片、粘包、非法输入恢复、大数精度、跨模块 Json 状态和纯 .cer DNS 客户端；结束时清理自建进程。没有性能采样或全量测试。

`run-project --check --allow-io` 只做链接和检查。多文件 Actor 当前链接为一个受管程序与目录，由 async main 启动；`--actor` 直接选择项目 Actor、原生 Actor 工程构建、独立模块热替换及 Shell 导入 Actor 尚未开放。改变 Actor 所属模块会改变其名义身份，不能视为兼容的原位升级。

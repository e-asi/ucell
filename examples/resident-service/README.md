# 常驻 Actor 服务示例

本批仅编译和静态检查，未运行程序或服务。完整语义见[常驻 Actor 服务与请求隔离](../../docs/architecture/services/常驻Actor服务与请求隔离.md)。

`main.cer` 的 Counter 提供 Add/Get/Delayed/Identity/Quit。源码编译一次，每行请求处理后保留 Actor 状态；Quit 用 self/stop 结束根 Actor。

```text
ucell serve examples/resident-service/main.cer --actor Counter
```

启动后可依次输入（使用示意，未执行）：

```text
Add(5)
Get()
Delayed(2)
Identity()
Quit()
```

stdout 为 NDJSON：先 ready，再逐请求报告，最后 closed；print 进入报告 stdout 字段。输入使用 CER 常量调用，不是 JSON 请求。每请求共享 fuel/输出/30 秒默认 timeout，等待本请求子消息收尾后才进入下一条；状态和子实例保留，已提交的副作用不回滚。

`children.cer` 的 Gateway 将 Worker 引用保存在 Vec 状态中，演示跨请求创建、调用、停止：

```text
ucell serve examples/resident-service/children.cer --actor Gateway
```

```text
Create()
Add(0,5)
Add(0,2)
Remove(0)
:quit
```

只编译和验证请求形状，不执行任何 Handler：

```text
ucellc serve examples/resident-service/main.cer --actor Counter --check --request 'Add(5)' --request 'Get()' --request 'Identity()' --request 'Quit()'
ucellc serve examples/resident-service/children.cer --actor Gateway --check --request 'Create()' --request 'Add(0,5)' --request 'Remove(0)'
```

`:info` 查看 Handler 目录；`:quit`/`:stop` 或 EOF 关闭整个会话。错误请求返回诊断，正常清理后继续；超长/无效 UTF-8 输入或不能隔离收尾时关闭。Rust 嵌入示例为 `src/ucell-eval/examples/resident_service.rs`，只编译未执行。

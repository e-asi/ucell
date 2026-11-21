# 常驻 Actor 服务与请求隔离（2026-11-12 源码批次）

后续源码：[Actor 生命周期、监视与监督](../runtime/Actor生命周期监视与监督.md)新增 monitor/down/demonitor、link/unlink、exit、单子监督及本地名字；ready/:info 新增 lifecycle 计数，根异常关闭返回 actor_failed。下文记录首批 serve 接口，相关待办以新文档为准；仍未运行服务验收。

在[本地 Actor 与消息调用](../../language/语言内本地Actor与消息调用.md)上增加 `ucell/ucellc serve`、可嵌入的常驻会话，以及语言内 `self/stop`。源码编译一次，入口 Actor 和子 Actor 的已提交状态在后续请求间保留，每次请求重新分配预算。当前只通过 Cargo 编译和源码静态检查，尚未启动服务或运行示例。

## 命令与输入协议

```text
ucell serve examples/resident-service/main.cer --actor Counter
ucell serve examples/resident-service/children.cer --actor Gateway --timeout-ms 30000
```

入口必须是单源码中已声明的 Actor，无需 main。命令启动后从 stdin 顺序接收 UTF-8 行，每行只允许一个 Handler 调用：

```text
Add(5)
Get()
Delayed(2)
Identity()
Quit()
```

Handler 可用名字或稳定 ID，例如 `2()` 等价于该示例的 Get()；参数是按 Handler 声明类型检查的纯常量，支持既有字符串、集合和聚合编码。可带一个结尾分号，不允许任意语句、函数定义或请求内的副作用表达式。ActorRef 不能由输入常量导入；JSON 中的引用调试 ID 也不能作为后续请求参数。子 Actor 的引用由源码保存到状态或在消息间传递。

| 输入 | 行为 |
|---|---|
| `Handler(constants)` | 执行一条业务请求，等待本次已接受的子消息、报告和回执收尾后回复 |
| `:info` | 返回入口 Actor 名称和 Handler 名称/稳定 ID，不执行 Handler |
| `:quit` / `:stop` | 关闭整个会话，包括子 Actor、等待和驱动 |
| 空行 | 忽略 |
| EOF | 关闭整个会话，最后一行可以不带换行 |

stdin 行最大 64 KiB（含换行）；源码与常量另受现有 token、嵌套和语句大小限制。输入过长、无效 UTF-8 或 stdin 错误会终止会话，不无限分配或无限丢弃输入。普通请求解析/类型错误返回失败报告后继续接收下一行。

## 输出协议

stdout 始终为逐行 JSON（NDJSON），无需传 --json；启动、选项或源码错误也输出结构化诊断。启动完成首先输出：

```json
{"event":"ready","protocol":"cer-lines-v1","actor":"Counter","checkedOnly":false,"handlers":[{"id":1,"name":"Add"},{"id":2,"name":"Get"},{"id":3,"name":"Delayed"},{"id":4,"name":"Identity"},{"id":5,"name":"Quit"}],"requestTypes":[]}
```

上例为协议格式说明，不是本批运行结果。业务请求回复在已有动态执行报告前加上字符串 `requestId`，从 "1" 递增；空行和已识别的控制命令不占用 ID。报告保留 `ok/exitCode/result/stdout/diagnostics/checkedOnly/resultType/stats`；i64/u64 仍编码为十进制字符串。源码 print 只进入报告的 stdout 字段，不混入协议流。

`:info` 返回同类元数据，event 为 info。退出输出 `{"event":"closed","reason":"eof"}` 等事件；reason 还包括 quit、stop、actor_stopped、cleanup_failed、not_idle。输出上限保持每个 JSON 对象 8 MiB，超限使用 E_JSON_LIMIT 有界失败对象。

每行的 exitCode 表示该请求是否成功。会话正常 EOF/控制命令/根 Actor 停止时进程退出 0，即使此前某行失败；启动、致命输入/输出错误或请求无法隔离收尾时退出 1。业务 Result::Err 是正常的类型化返回，运行时 Fault 才使该请求失败。

输入是逐行 CER 常量调用，输出是 NDJSON；没有把 JSON 对象当作输入请求。当前协议串行执行，没有并发 requestId 路由，也不能在同一 stdin 中用下一行取消正在执行的请求；用每请求 timeout 控制等待，嵌入 API 另支持宿主取消标志。

## 状态、预算与失败处理

成功的 Handler 继续按原有回合机制整体提交自身状态；子 Actor 各自提交，实例保留在会话中。请求边界必须达到逻辑静止：没有执行或排队的消息，也没有控制线程中的操作、send 完成跟踪或暂缓回执。下次请求不会继承上一请求的报错、输出缓冲或累计 fuel。

| 配额 | 常驻会话语义 |
|---|---|
| --fuel（默认 10,000,000） | 每请求新建共享 ledger，根、async/helper、call/send 派生消息累计扣除 |
| --output-bytes（默认 1 MiB） | 每请求所有消息共享输出额度，收尾后取走报告 |
| --timeout-ms（默认 30,000） | 从该请求准入开始计算，覆盖根与子消息；没有启动时就开始消耗的会话绝对截止 |
| --max-depth（默认 128） | 各 Actor 内 async/helper 调用栈深度 |
| --memory-bytes（默认 64 MiB） | 各执行帧的逻辑内存限制，尚非整个服务同时占用总量 |
| --max-actors / --mailbox-capacity（默认 64/64） | 会话级实例及邮箱容量，实例上限含入口；分别可设置为 1–128 / 1–4096 |

每次 effect 捕获原调用 options；子消息使用其共享预算与截止，不能从 Service 启动默认值重新获得额度。实例和 mailbox 配额不会随请求续期；停止实例后释放实例表容量，slot 单调分配，不重新使用旧引用身份。

请求失败、超时、取消或额度耗尽时，清理带该 ledger 的排队/活动帧，撤销等待，并收集已完成和已取消的调用报告。正常收尾后可以继续下一请求；清理无法在协作宽限内静止时，关闭会话，避免旧工作混入新请求。宽限使用 1 秒检查窗口，并非可抢占系统调用/集合原语的硬实时保证。

已经提交的其他 Actor 状态和已提交的外部 I/O 不回滚；失败请求中已经创建的空闲子实例也可能保留到显式 stop 或会话关闭。没有整个 Actor 组的事务。文件工作池中的 syscall 可能继续完成，但精确等待票据阻止迟到回执恢复下一请求；这些限制沿用[标准库 I/O](标准库异步文件与TCP.md)。

组输出按调用报告收集顺序拼接，不保证跨 Actor 的全局打印时间顺序。fuel 使用 ledger 累计量；peak_memory_bytes 是各帧峰值的最大值，尚不是组总内存峰值。持久 Actor 状态和元数据也不是 RSS 硬配额。

## 语言内 self 与 stop

```cer
async on Quit() {
    me:ActorRef<Counter>=await self(Counter);
    await stop(me,Counter);
}
```

- `await self(Counter)` 返回当前 Actor 的引用。必须显式指定已声明的 Actor 类型；运行时检查当前实例类型。普通 async helper 沿用所在 Actor 上下文，无状态动态 main 不能冒充 Counter。
- `await stop(ref,Counter)` 返回 `void`，编译器检查引用与指定 Actor 类型；运行时继续检查组、slot 和 type identity。
- 停止自己时，立即封闭新消息准入并取消排队消息，允许当前回合继续 await、返回和提交；当前回合终结后关闭实例。若当前回合之后失败，实例仍关闭，状态不会为失败回合提交。
- 停止其他 Actor 时，移除实例并取消其活动/排队消息和等待；不会等待业务 Handler 成功完成。控制线程回收已终结实例，旧引用永久失效。

self/stop 与 spawn/send/call 一样必须 await，是 managed 本地 Actor profile 的保留操作。没有隐式 self() 类型推导、退出原因消息、monitor/link、监督重启或远程停止。停止根 Actor 会使 serve 在本条回复后关闭整个会话；停止子 Actor 则会话可以继续。

## 嵌入接口与静态模式

`ucell_eval::resident::Plan::compile(source, actor, Config)` 编译源码与可达 Handler/async/I/O 图；`check_request` 只验证一条请求并返回结果类型。`Plan::start` 创建 VM、Service 和默认状态入口；`Session::request(&mut self, source)` 串行执行并返回原有 Execution，`shutdown` 或 Drop 关闭。

Config.options 沿用 fuel/内存/输出/深度/取消设置；绝对 options.deadline 在常驻模式拒绝，改用 Config.request_timeout。Config.runtime.io 显式授权文件/TCP，可达子 Handler 同样检查授权；CLI 使用 --allow-io [--io-root DIR]。check_only 计划禁止 start。嵌入源码见 `src/ucell-eval/examples/resident_service.rs`。

低级 Service 新增 take_local_report_when_idle 和按共享 ledger 的 cancel_request。前者要求宿主独占消息准入并确保旧工作已静止，不能当作并发请求之间的原子事务接口；上层 Session 通过私有 Service 和 &mut self 保证顺序。

```text
ucellc serve examples/resident-service/main.cer --actor Counter --check --request 'Add(5)' --request 'Get()' --request 'Identity()' --request 'Quit()'
ucellc serve examples/resident-service/children.cer --actor Gateway --check --request 'Create()' --request 'Add(0,5)' --request 'Remove(0)'
cargo check -p ucell-eval --example resident_service --locked
```

serve --check 输出 event=checked、Handler 目录和 requestTypes，然后退出；不创建 VM、驱动线程或读取请求 stdin，也不执行 Handler、定时器或业务 I/O。常量检查并不会证明 Remove(0) 的运行时索引存在。

本批只做上述静态源码衔接和 Cargo 编译；主源码、子实例与工作区日志分别为 `target/resident-service-source-check.log`、`target/resident-service-children-check.log`、`target/resident-service-workspace-check.log`。未运行测试、示例、服务、文件/网络 I/O、Clippy 或 Linux/原生验收。

后续继续：监督/monitor/link 与退出通知、Shell 绑定/重置、并发请求协议、持久网络监听与连接、部署信号接管、远程 Actor 和新状态热更新。当前常驻 stdin 端点不等同于完整的 1.0 服务部署与验收。

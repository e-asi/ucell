# 非阻塞的版本化 Actor Wire 结果回调

`VersionedActorRef::try_send_wire_with_callback` 会把一个规范 `WireEnvelope`
连同自有的 `FnOnce(Result<Value, GuestError>)` 完成回调一起入队，并立即返回
一个有界的 Actor 邮箱准入结果。发送被拒时，会在 `Full` / `Closed` /
`RuntimeStopped` 情况下**原样返回**该 `WireEnvelope`，从而支持传输层背压。

Actor 仍然在自己的串行化回合中调用 `ProgramCell::dispatch`：入站的 Wire 参数
会针对当前已激活的程序进行适配，而状态迁移无法与 dispatch 互斥锁发生竞争。
dispatch 返回后，`ReplySink::Callback` 收到自有结果。回调中的 panic 与
Actor 内部 handler 循环相互隔离。

既有的裸同步 `call_wire` 与 `commit_ticket` 路径通过 `ReplySink::Channel`
保持原有的 mpsc 完成语义。这个通用回调**不会**给 `ucell-app` 引入网络依赖；
一个独立的 Host 适配层可以负责编码结果并把回复排入套接字。

回调**本意**是有界/非阻塞的：它运行在 Actor 回合内，因此重活应当改走 Host 的
副作用池。**未做任何编译或测试。**

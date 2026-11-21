# 持久 TCP 与纯 .cer 服务（2026-11-15）

后续已补[文本转换、可靠帧、JSON 与 DNS](文本帧JSON与DNS.md)，并实际执行[完整 JSON 请求链路](../../../examples/json-service/README.md)。下文保留持久 socket 的基础接口与资源语义。

本批从真实服务最早的阻断点补起：原标准库只有一次性 tcp_exchange，无法由 .cer 自行监听和持续处理连接。现在沿用 run/eval、async、Actor、效果驱动和等待唤醒，新增持久网络接口。没有扩展发布工具。

Erlang [gen_tcp 官方接口与示例](https://www.erlang.org/doc/apps/kernel/gen_tcp.html)提供 listen/accept/connect/send/recv，并展示多个进程共享监听器的服务方式。本批以这个能力范围为参照，先接入显式 await 的被动收发；不宣称已经覆盖 gen_tcp 的全部选项或整体性能超过 Erlang。

## 语言接口

均须 --allow-io；返回的错误为 String。Socket 编号是 VM 内部资源编号，使用 u64 承载，不是裸系统文件描述符。

| 调用 | 返回值 | 语义 |
| --- | --- | --- |
| std::net::tcp_listen(address:String) | Result<u64,String> | 监听数字 IP:port，端口 0 可由 OS 分配 |
| std::net::tcp_connect(address:String) | Result<u64,String> | 非阻塞建立持久连接 |
| std::net::tcp_accept(listener:u64) | Result<u64,String> | 等待一个连接；同一监听器支持多个 FIFO accept 等待者 |
| std::net::tcp_read(socket:u64,max_bytes:u64) | Result<Binary,String> | 返回一段已有数据，长度不超过上限；空 Binary 表示 EOF |
| std::net::tcp_read_exact(socket:u64,bytes:u64) | Result<Binary,String> | 累积到指定字节数，提前 EOF 报错 |
| std::net::tcp_write(socket:u64,bytes:Binary) | Result<u64,String> | 完成全部本地 socket 写入，返回字节数；不代表对端业务确认 |
| std::net::tcp_close(socket:u64) | Result<bool,String> | 关闭资源并终结其等待操作，重复关闭返回 false |
| std::net::tcp_local_addr(socket:u64) | Result<String,String> | 查询本地实际地址，支持监听器和连接 |
| std::net::tcp_peer_addr(socket:u64) | Result<String,String> | 查询连接对端地址 |

读长度须为 1..512 KiB，写数据最多 512 KiB，仍受配置的更小 max_bytes 限制。空写成功返回 0。错误句柄、跨 VM 句柄或资源种类不匹配被拒绝；底层编号在进程内不复用，避免旧编号误指向新资源。

类型签名由编译器保留并注入，用户不能重定义占位实现。普通 async main、Actor Handler 和 Shell 共用已有 Owned 执行路径；未增加同步阻塞 socket API，也未扩展原生 async 帧 ABI。

## 调度、关闭与所有权

socket 全部由专用 I/O 线程持有。文件仍用有界文件工作池；原 tcp_exchange 与新 socket 各有 Mio readiness，由同一线程有界驱动。Actor Worker 不执行 socket 系统调用、DNS 或阻塞等待。

每连接允许一个待读和一个待写并行，重复同方向操作返回错误；监听器允许多个 accept 排队。每次就绪服务最多 32 次调用和 64 KiB 工作，未完成的公平执行片进入 dirty 队列，WouldBlock 则等待真实 readiness，避免部分读写后忙循环或丢边沿。空闲连接不会主动拉取业务数据。

默认每个标准 I/O 驱动最多 128 个打开的 socket 和 64 个在途效果，Rust Config 可调整至 4096/128；累计在途请求默认 16 MiB。新读操作把预留输出字节也计入准入预算。创建结果尚未成功投递而取消/丢弃时，驱动回收新资源；已交给 VM 的资源由创建 Actor 控制，Actor 停止或失效后回收。整个 VM 关闭也会关闭全部资源和等待。

接受出的连接归执行 accept 的 Actor，监听器继续归创建它的 Actor；可以把编号传给同 VM 的其他 Actor 使用，原控制 Actor 退出仍会关闭该资源。本批尚无 controlling_process/显式控制权转移，也没有线性 socket 类型或跨节点迁移编号。

操作使用原调用的绝对等待期限。accept 取消/超时只移除该等待者，保留监听器。连接建立、读或写取消/超时会关闭对应流；尤其完整读取中已消费的前缀、已部分写入的数据不能重新执行来“恢复”。关闭连接会使另一方向等待也结束；关闭监听器会结束它的 accept 等待，不关闭已接受的其他连接。

## 服务范围与后续

[main.cer](../../../examples/tcp-service/main.cer)使用固定两个 Worker 共享 accept，逐连接循环读请求，交给 Counter Actor 更新状态，再写出响应。固定池避免每条连接新建并永久积累 Actor。客户端 EOF 后资源关闭，有限连接模式等待 Worker 结束后再关监听器，主程序不会提前结束而取消后台工作。

已实际执行两个并发连接、长连接多次请求、纯 .cer 客户端和服务端，另有 socket 预算/取消/过期/碎片/全双工/Actor 停止资源回收的定向检查。不是 HTTP/JSON 服务框架，也不是跨平台或性能验收。

文本转换、两种可靠帧、Json 值和异步 DNS 已在后续批次接入。下一步补启动参数与模块内 Actor 链接、连接控制权转移、操作级超时、主动消息/多路等待、监督与优雅关闭；纯值函数原生后端仍待完成。更完整泛型类型和所有权保持既有 1.0 清单，不继续扩张专用发布命令。

[可直接运行的服务示例](../../../examples/tcp-service/README.md)、[本批核心核对及验证](../../工程记录/cer服务核心能力与持久TCP-2026-11-15.md)。

# API 文档索引

> 由 `ucell doc` 根据源码 `//!` 与 `///` 注释自动生成。

| 模块 | 导出类型 | 导出函数 | 说明 |
| --- | ---: | ---: | --- |
| [`std_application`](std_application.md) | 3 | 7 | OTP 应用（`Application`）生命周期、环境配置与优雅停机模块。 |
| [`std_atomic`](std_atomic.md) | 0 | 20 | 跨 Actor 共享的顺序一致（SeqCst）原子量，支持 bool、i64、u64。 |
| [`std_bigint`](std_bigint.md) | 1 | 9 | 任意精度十进制有符号大整数模块（低位在前的十进制数位数组表示）。 |
| [`std_binary`](std_binary.md) | 0 | 17 | 二进制字节串的边界检查、拼接与编码。 |
| [`std_config`](std_config.md) | 0 | 9 | 配置文本解析、合并和按键读取。 |
| [`std_decimal`](std_decimal.md) | 1 | 8 | 精确十进制小数模块（支持 0～4096 位小数刻度与银行家舍入）。 |
| [`std_distributed`](std_distributed.md) | 1 | 5 | OTP 分布式节点状态查询与集群视图封装模块。 |
| [`std_dns`](std_dns.md) | 0 | 2 | 异步 DNS 查询。 |
| [`std_fs`](std_fs.md) | 0 | 18 | 受控异步文件 I/O 模块（运行时需启用 `--allow-io`，可用 `--io-root` 限定根目录）。 |
| [`std_gen_server`](std_gen_server.md) | 4 | 9 | OTP `GenServer` 通用有状态服务契约与辅助模块。 |
| [`std_hex`](std_hex.md) | 0 | 4 | 十六进制编解码与 `Binary` 拼接模块。 |
| [`std_http`](std_http.md) | 0 | 10 | HTTP/1.x 请求与响应的解析、HTTP/1.1 报文构造和分块解码。 |
| [`std_http1`](std_http1.md) | 0 | 4 | 基于现有 TCP 或 TLS 连接的 HTTP/1.x 异步报文收发。 |
| [`std_http2`](std_http2.md) | 0 | 18 | HTTP/2 客户端与服务端，支持明文直连及 TLS ALPN。 |
| [`std_http3`](std_http3.md) | 0 | 18 | HTTP/3 客户端与服务端，基于 QUIC 和 TLS。 |
| [`std_io`](std_io.md) | 0 | 8 | 标准输出（stdout）打印模块。 |
| [`std_json`](std_json.md) | 0 | 20 | JSON 解析、构造、访问与序列化模块。 |
| [`std_list`](std_list.md) | 2 | 3 | 不可变单向链表模块，配合 `[a, b | tail]` 字面量与模式匹配使用。 |
| [`std_math`](std_math.md) | 0 | 12 | 通用数学函数模块（支持 `i8`～`i128` / `u8`～`u128` 泛型整数与浮点极值）。 |
| [`std_mutex`](std_mutex.md) | 0 | 5 | 同一运行域内的互斥锁。锁的持有资格属于取得它的 Handler 回合。 |
| [`std_option`](std_option.md) | 0 | 4 | `Option<T>` 可选值辅助模块。 |
| [`std_queue`](std_queue.md) | 1 | 4 | 双栈实现的先进先出（FIFO）队列模块。 |
| [`std_result`](std_result.md) | 0 | 5 | `Result<T, E>` 结果与错误处理辅助模块。 |
| [`std_set`](std_set.md) | 1 | 5 | 无重复元素集合（Set）模块。 |
| [`std_stack`](std_stack.md) | 1 | 4 | 后进先出（LIFO）栈模块。 |
| [`std_string`](std_string.md) | 0 | 16 | UTF-8 字符串常用工具模块。 |
| [`std_supervisor`](std_supervisor.md) | 4 | 9 | OTP 声明式监督树（`Supervisor`）策略与子进程规格模块。 |
| [`std_table`](std_table.md) | 0 | 18 | 当前运行域的分片共享表。支持版本化条件更新、独立读取快照和批量操作。 |
| [`std_tcp`](std_tcp.md) | 2 | 42 | TCP 字节流、长度帧及控制 Actor 的主动与被动收包。网络操作在等待期间挂起当前任务。 |
| [`std_term`](std_term.md) | 1 | 51 | 动态纯数据模块，可在容器中混放数值、字符、atom、字符串、Binary 和嵌套 Term。 |
| [`std_test`](std_test.md) | 0 | 6 | 单元测试断言辅助模块。 |
| [`std_time`](std_time.md) | 0 | 4 | 异步定时器与单调时钟模块（调用自动推导挂起）。 |
| [`std_tls`](std_tls.md) | 0 | 6 | TLS 监听及连接。返回的句柄使用 `std_tcp` 接口收发与关闭。 |
| [`std_tree`](std_tree.md) | 2 | 4 | 受托管堆承载的递归二叉树模块。 |
| [`std_ws`](std_ws.md) | 0 | 20 | WebSocket 客户端与服务端，支持 ws、wss、子协议和控制消息。 |

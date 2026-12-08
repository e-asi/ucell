# API 文档索引

> 由 `cel doc` 根据源码 `//!` 与 `///` 注释自动生成。

| 模块 | 导出类型 | 导出函数 | 说明 |
| --- | ---: | ---: | --- |
| [`std_application`](std_application.md) | 3 | 7 | OTP 应用（`Application`）生命周期、环境配置与优雅停机模块。 |
| [`std_atomic`](std_atomic.md) | 0 | 20 | 跨 Actor 共享的顺序一致（SeqCst）原子量，支持 bool、i64、u64。 |
| [`std_bag_table`](std_bag_table.md) | 0 | 19 | 当前运行域的分片一键多值去重表（ETS `bag` 语义）。 |
| [`std_base64`](std_base64.md) | 0 | 6 | 仿 Erlang `base64` 的 Base64 / Base64URL 编解码模块。 |
| [`std_bigint`](std_bigint.md) | 1 | 9 | 任意精度十进制有符号大整数模块（低位在前的十进制数位数组表示）。 |
| [`std_binary`](std_binary.md) | 0 | 28 | 二进制字节串的边界检查、拼接与编码。 |
| [`std_cache_table`](std_cache_table.md) | 0 | 21 | Redis 风格高性能分片缓存表（`cache_table`）：支持毫秒 TTL 过期与 O(1) 采样近似 LRU 淘汰。 |
| [`std_calendar`](std_calendar.md) | 0 | 17 | 仿 Erlang `calendar` 的纯 `.cer` 格里高利历法与时间戳换算模块（100% 走 Cranelift JIT）。 |
| [`std_code`](std_code.md) | 0 | 15 | Per-VM module discovery and versioned loading. |
| [`std_config`](std_config.md) | 0 | 9 | 配置文本解析、合并和按键读取。 |
| [`std_crypto`](std_crypto.md) | 0 | 17 | 仿 Erlang `crypto` 的哈希、HMAC 与常量时间比较模块。 |
| [`std_debug`](std_debug.md) | 0 | 2 | 运行时调试与执行堆栈观测模块。 |
| [`std_decimal`](std_decimal.md) | 1 | 8 | 精确十进制小数模块（支持 0～4096 位小数刻度与银行家舍入）。 |
| [`std_distributed`](std_distributed.md) | 1 | 5 | OTP 分布式节点状态查询与集群视图封装模块。 |
| [`std_dns`](std_dns.md) | 0 | 2 | 异步 DNS 查询。 |
| [`std_duplicate_bag_table`](std_duplicate_bag_table.md) | 0 | 19 | 当前运行域的分片一键多值可重复表（ETS `duplicate_bag` 语义）。 |
| [`std_filename`](std_filename.md) | 0 | 11 | 仿 Erlang `filename` 的纯 `.cer` 路径处理模块（零 I/O，100% 走 Cranelift JIT）。 |
| [`std_fs`](std_fs.md) | 0 | 18 | 受控异步文件 I/O 模块（运行时需启用 `--allow-io`，可用 `--io-root` 限定根目录）。 |
| [`std_gen_server`](std_gen_server.md) | 4 | 9 | OTP `GenServer` 通用有状态服务契约与辅助模块。 |
| [`std_glock`](std_glock.md) | 5 | 23 | 基于 eGLock（AICells，MIT）的同域分槽键锁。 |
| [`std_hex`](std_hex.md) | 0 | 4 | 十六进制编解码与 `Binary` 拼接模块。 |
| [`std_http`](std_http.md) | 0 | 10 | HTTP/1.x 请求与响应的解析、HTTP/1.1 报文构造和分块解码。 |
| [`std_http1`](std_http1.md) | 0 | 6 | 基于现有 TCP 或 TLS 连接的 HTTP/1.x 异步报文收发。 |
| [`std_http2`](std_http2.md) | 0 | 18 | HTTP/2 客户端与服务端，支持明文直连及 TLS ALPN。 |
| [`std_http3`](std_http3.md) | 0 | 18 | HTTP/3 客户端与服务端，基于 QUIC 和 TLS。 |
| [`std_io`](std_io.md) | 0 | 8 | 标准输出（stdout）打印模块。 |
| [`std_json`](std_json.md) | 0 | 20 | JSON 解析、构造、访问与序列化模块。 |
| [`std_list`](std_list.md) | 2 | 3 | 不可变单向链表模块，配合 `[a, b | tail]` 字面量与模式匹配使用。 |
| [`std_lists`](std_lists.md) | 0 | 30 | 仿 Erlang `lists` 的纯 `.cer` 序列操作模块（100% 走 Cranelift JIT）。 |
| [`std_logger`](std_logger.md) | 0 | 14 | 仿 Erlang `logger` 的分级与结构化日志模块（纯 `.cer`，100% 走 Cranelift JIT）。 |
| [`std_maps`](std_maps.md) | 0 | 15 | 仿 Erlang `maps` 的纯 `.cer` 映射操作模块（100% 走 Cranelift JIT）。 |
| [`std_math`](std_math.md) | 0 | 12 | 通用数学函数模块（支持 `i8`～`i128` / `u8`～`u128` 泛型整数与浮点极值）。 |
| [`std_mutex`](std_mutex.md) | 0 | 6 | 同一运行域内的互斥锁。锁的持有资格属于取得它的 Handler 回合。 |
| [`std_node_message`](std_node_message.md) | 0 | 9 | 点对点消息。每条消息是四字节大端正文长度，随后是 Binary 或 UCT Term 正文。 |
| [`std_observer`](std_observer.md) | 0 | 1 | Start the current VM's browser Observer and return its authenticated URL. |
| [`std_option`](std_option.md) | 0 | 4 | `Option<T>` 可选值辅助模块。 |
| [`std_ordered_set_table`](std_ordered_set_table.md) | 0 | 30 | 当前运行域的有序共享表（ETS `ordered_set` 语义）。 |
| [`std_ordsets`](std_ordsets.md) | 0 | 13 | 仿 Erlang `ordsets` 的有序无重复集合模块（升序 `Vec<T>` + 二分查找 + 线性归并）。 |
| [`std_pg`](std_pg.md) | 1 | 7 | 仿 Erlang `pg`（Process Groups）的命名分组注册与广播成员管理模块（纯 `.cer`）。 |
| [`std_process_dict`](std_process_dict.md) | 0 | 6 | Actor 私有的进程字典。当前 Actor 的 Handler 可以跨回合读写同一个字典。 |
| [`std_proplists`](std_proplists.md) | 0 | 7 | 仿 Erlang `proplists` 的属性列表（`Vec<{K, V}>`）查询与维护模块。 |
| [`std_queue`](std_queue.md) | 1 | 16 | 双栈实现的先进先出（FIFO）双端队列模块（兼容既有 `push`/`pop` 与 Erlang `queue` 接口）。 |
| [`std_rand`](std_rand.md) | 1 | 7 | 仿 Erlang `rand` 的纯 `.cer` 高速伪随机数模块（Xorshift64，100% 走 Cranelift JIT）。 |
| [`std_re`](std_re.md) | 0 | 6 | 仿 Erlang `re` 的线性时间正则表达式模块（Thompson NFA，免疫 ReDoS）。 |
| [`std_result`](std_result.md) | 0 | 5 | `Result<T, E>` 结果与错误处理辅助模块。 |
| [`std_set`](std_set.md) | 1 | 5 | 无重复元素集合（Set）模块。 |
| [`std_sets`](std_sets.md) | 1 | 13 | 仿 Erlang `sets` 的纯 `.cer` 集合模块（基于 `Map<T, bool>`，支持集合代运算）。 |
| [`std_stack`](std_stack.md) | 1 | 4 | 后进先出（LIFO）栈模块。 |
| [`std_string`](std_string.md) | 0 | 18 | UTF-8 字符串常用工具模块。 |
| [`std_supervisor`](std_supervisor.md) | 4 | 9 | OTP 声明式监督树（`Supervisor`）策略与子进程规格模块。 |
| [`std_table`](std_table.md) | 0 | 45 | 当前运行域的分片共享表。支持版本化条件更新、独立读取快照和批量操作。 |
| [`std_tcp`](std_tcp.md) | 2 | 42 | TCP 字节流、长度帧及控制 Actor 的主动与被动收包。网络操作在等待期间挂起当前任务。 |
| [`std_term`](std_term.md) | 1 | 51 | 动态纯数据模块，可在容器中混放数值、字符、atom、字符串、Binary 和嵌套 Term。 |
| [`std_test`](std_test.md) | 0 | 6 | 单元测试断言辅助模块。 |
| [`std_time`](std_time.md) | 0 | 5 | 异步定时器与单调时钟模块（调用自动推导挂起）。 |
| [`std_timer`](std_timer.md) | 0 | 13 | 仿 Erlang `timer` 的异步定时、时间单位换算与截止时间工具模块。 |
| [`std_tls`](std_tls.md) | 0 | 6 | TLS 监听及连接。返回的句柄使用 `std_tcp` 接口收发与关闭。 |
| [`std_tree`](std_tree.md) | 2 | 4 | 受托管堆承载的递归二叉树模块。 |
| [`std_uri_string`](std_uri_string.md) | 0 | 9 | 仿 Erlang `uri_string` 的纯 `.cer` RFC 3986 URI 解析、重组与百分比编解码模块。 |
| [`std_ut_tc`](std_ut_tc.md) | 5 | 11 | 测量回调的单调时间、延迟分布、吞吐量和调用方指定的内存指标。 |
| [`std_ws`](std_ws.md) | 0 | 20 | WebSocket 客户端与服务端，支持 ws、wss、子协议和控制消息。 |
| [`std_zip`](std_zip.md) | 0 | 10 | 仿 Erlang `zip` 的内存 ZIP 归档读写模块（Store/Deflate + CRC-32 校验 + 压缩炸弹限额）。 |
| [`std_zlib`](std_zlib.md) | 0 | 8 | 仿 Erlang `zlib` 的压缩、解压与校验和模块（底层走受控 Rust 原生 ValueBuiltin + JIT 直调）。 |
| [`std_zset_table`](std_zset_table.md) | 0 | 22 | Redis 风格有序集合共享表（`zset_table`）。 |

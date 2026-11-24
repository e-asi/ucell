# 服务配置库、HTTP/1.1 与分隔符读取（2026-11-15）

面向"用 .cer 写完整服务"补齐三块：配置读取、HTTP 协议报文、以及读到协议分隔符的底层读。全部为受预算约束的纯函数（`tcp_read_until` 除外，它沿用显式 I/O 授权与异步效果），受管与同步 LLVM 原生两条路径共用同一份 `value_builtins` 签名表，新增函数不需要单独接原生 ABI。

## 配置库 std::config

配置文件是扁平 `section.key` 文本。`[server]` 只是给后续键加 `server.` 前缀，不构造嵌套对象，因此键里含点也不会产生歧义。

| 纯函数 | 返回值 | 说明 |
| --- | --- | --- |
| std::config::parse(text:String) | Result<Json,String> | 解析文本，值为字符串对象 |
| std::config::merge(base:Json, overlay:Json) | Result<Json,String> | 对象递归合并，overlay 覆盖 base |
| std::config::get(config:Json, path:String) | Option<Json> | 先整键精确匹配，再按点路径下钻 |
| std::config::string(config:Json, path:String, default:String) | String | 缺失或非标量返回默认值 |
| std::config::integer(config:Json, path:String, default:i64) | Result<i64,String> | 缺失取默认值，存在但非法报错 |
| std::config::boolean(config:Json, path:String, default:bool) | Result<bool,String> | true/false/yes/no/on/off/1/0，大小写不敏感 |
| std::config::required(config:Json, path:String) | Result<String,String> | 缺失或非字符串报错 |
| std::config::keys(config:Json) | Result<Vec<String>,String> | 顶层键，已排序 |
| std::config::set(config:Json, path:String, value:String) | Result<Json,String> | 返回新对象，不修改入参 |

文本语法：空行与 `#`/`;` 开头的行忽略；`key = value` 或 `key: value`；值两侧空白裁剪；成对单引号保留原文，双引号支持 `\\ \" \n \t \r` 转义；`key =` 是合法空字符串。**不支持行尾注释**（值里可能出现 `#`），需要注释请单独一行。

键与 section 名限 `[A-Za-z0-9_.-]`、1..192 字节；单个配置最多 4096 键、文本最多 512 KiB；重复键报错而不是静默覆盖。区分"缺失"与"非法"：`integer`/`boolean` 对缺失值返回默认值，对写错的值报错，避免打错端口号却静默回落。

## HTTP/1.1 std::http

报文统一用 Json 表示，`body` 字段是 hex 字符串（配合 `std::binary::hex_decode` 取回 `Binary`），`length` 是该报文实际消耗的字节数，便于同一连接上继续解析后续请求。

| 纯函数 | 返回值 | 说明 |
| --- | --- | --- |
| std::http::parse_head(bytes:Binary) | Result<Json,String> | 只解析头部，不要求 body 已到达 |
| std::http::parse_request(bytes:Binary) | Result<Json,String> | 完整请求，含 body |
| std::http::parse_response_head(bytes:Binary) | Result<Json,String> | 只解析响应头，不要求 body 已到达 |
| std::http::parse_response(bytes:Binary) | Result<Json,String> | 完整响应 |
| std::http::build_response(status:u64, headers:Json, body:Binary) | Result<Binary,String> | 生成响应字节 |
| std::http::header(message:Json, name:String) | Option<String> | 名字大小写不敏感 |
| std::http::chunk_size(line:Binary) | Result<u64,String> | 解析一个 chunk 头的大小 |
| std::http::decode_chunked(body:Binary, max:u64) | Result<Binary,String> | 解码完整 chunked 消息体 |

`parse_head` 是流式**服务端**的入口：先用 `tcp_read_until(socket, "\r\n\r\n")` 读到头部结束，再解析、再决定是否读 body。返回额外字段 `content_length:u64` 与 `transfer_encoding`（无编码时是 `None`，即 JSON `null`）。

`parse_response_head` 是同一套做法的**客户端**版本：响应头先到、body 长度写在头里，所以必须能在 body 尚未到达时解析。它返回 `version`/`status`/`reason`/`headers`/`content_length`/`transfer_encoding`/`length`，body 由调用方按 `content_length` 自己读。两个 `*_head` 都只接受对应的起始行——把状态行喂给 `parse_head`（或反过来）会明确报错，不会静默认出半个报文。

`parse_head` 与 `parse_response_head` 都接受 `Transfer-Encoding: chunked` 并把编码名返回给调用方，因为解块必须由调用方按连接逐块读取；其它编码仍拒绝。`parse_request`/`parse_response` 要求 body 已完整到达且长度已知，因此它们继续拒绝任何 `Transfer-Encoding`——只有 `decode_chunked` 能处理块体。

字段：请求为 `method`/`target`/`version`/`headers`/`body`/`length`（`parse_head` 无 `body`，有 `content_length` 与 `transfer_encoding`）；响应为 `version`/`status`/`reason`/`headers`/`body`/`length`（`parse_response_head` 同样无 `body`，有 `content_length` 与 `transfer_encoding`）。

`decode_chunked` 处理块大小（十六进制、允许 `;` 扩展）、块数据、最后的 `0` 块与 trailer，并拒绝截断数据、缺失的块尾 CRLF、超限累计和结束块之后的尾随数据。`chunk_size` 单独暴露给需要主动逐块读取的服务端。

限制与拒绝策略：报文 64 KiB、头部 16 KiB、最多 100 个头、target 8 KiB。以下一律显式报错，不做猜测：折行（obs-fold）头、`Transfer-Encoding`（含 chunked）、`Content-Length` 非十进制、body 少于声明长度、请求行字段数不对、非 HTTP/1.0 或 1.1 版本、状态码越界。重复头按 RFC 9110 用 `", "` 合并成一个字符串，调用方不会看到隐藏列表。头部名统一小写存储。

`build_response` 自行管理 `content-length` 与 `connection: keep-alive`：调用方传这两个头会被拒绝，避免出现声明与实际不一致的响应。头名必须是合法 token，头值不得含 CR/LF/NUL。

不支持 HTTP/2、chunked 请求体、expect-continue、压缩协商与 TLS——这些是传输层能力，不属于本库范围。

## 分隔符读取 std::net::tcp_read_until

| await 接口 | 返回值 |
| --- | --- |
| std::net::tcp_read_until(socket:u64, delimiter:Binary, max_bytes:u64) | Result<Option<Binary>,String> |
| std::net::tcp_read_until_or_shutdown(socket:u64, delimiter:Binary, max_bytes:u64) | Result<Option<Binary>,String> |

读到分隔符**并保留分隔符**后返回，剩余字节留在连接预读缓冲里供下次读取。分隔符 1..8 字节，`max_bytes` 1..512 KiB。两帧之间正常 EOF 返回 `None`；分隔符未读完就 EOF 或超过 `max_bytes` 返回错误并关闭流——半个头部不能当成完整请求。超时变体 `_timeout` 与其它 I/O 一致自动可用。

`_or_shutdown` 变体在进程请求停机且该连接没有在途数据时立即返回 `None` 并关闭连接，让常驻服务能在有限时间内收尾；普通变体不会被打断。两者共用同一份读取实现，只在停机检查处不同。

## 二进制拼接 std::binary::concat

`std::binary::concat(left:Binary, right:Binary) -> Result<Binary,String>` 返回新的 Owned 值，两份输入都不被修改。`std::binary::concat_parts(parts:Vec<Binary>) -> Result<Binary,String>` 按输入顺序组装各块，空列表返回空 Binary。两种操作的结果超过 512 KiB 时都按资源失败处理。

## 端到端

- [配置库示例](../../../examples/config-service/README.md)：默认值 + 覆盖层合并、类型化读取，受管与原生执行同源。
- [HTTP 协议示例](../../../examples/http-protocol/README.md)：解析请求、生成响应，受管与原生同源。
- [HTTP 服务](../../../examples/http-service/README.md)：配置文件决定监听地址，两个 Worker 并发 accept，keep-alive 复用连接，`/`、`/health`、`/echo`、404、400、413、501 全部实际请求验证。

## 当前边界

- 原生路径只覆盖同步纯函数；HTTP 服务本身是 async + Actor，仍走受管执行段。
- 服务端逐块读取 chunked 请求体并暂存各块（`read_chunked`），收到终止块与 trailers 后一次组装，再用 `decode_chunked` 校验并解码。原始数据最多 96 KiB，解码后最多 64 KiB，协议错误返回 400 并关闭连接。
- 进程级停机：`shutdown_signals::Guard` 用 `SetConsoleCtrlHandler` 只把标志置位，guest 清理走既有调度轮次；控制台关闭/强制终止没有宽限期。`CTRL_C_EVENT` 无法从无控制台的父进程注入，因此端到端验证走 in-language 的 `std::process::request_shutdown()`（服务里的 `/shutdown` 端点），它与信号走同一条 `process.requested()` → 中断在途 accept/read 的链路。
- 配置库不做环境变量覆盖、文件监听或热加载；HTTP 库没有 TLS、HTTP/2 或静态文件服务。
- 无性能基准、无 Linux/跨机验收。

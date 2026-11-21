# 文本、可靠帧、JSON 与 DNS（2026-11-15）

本批继续围绕 .cer 服务补核心能力。转换与 JSON 是受预算约束的纯函数；帧和 DNS 沿用显式 I/O 授权、异步效果及 Actor 唤醒。新增 [JSON 服务和域名客户端](../../../examples/json-service/README.md)，没有增加专用发布命令。

## 文本和二进制

| 纯函数 | 返回值 |
| --- | --- |
| std::text::encode_utf8(text:String) | Binary |
| std::text::decode_utf8(bytes:Binary) | Result<String,String> |
| std::binary::hex_encode(bytes:Binary) | String |
| std::binary::hex_decode(text:String) | Result<Binary,String> |

编码按完整 UTF-8 字节复制，保留 NUL、多字节字符与 emoji；解码严格拒绝无效字节，不用替换字符吞掉错误。hex 采用小写输出，解码接受大小写，拒绝奇数长度及非 hex 内容。单次输入和输出最多 512 KiB；hex 编码输入最多 256 KiB。非法编码通过 Result 返回，资源/执行预算超限仍按 VM 失败处理。

纯函数只读实参，返回独立 Owned 值，不需要 --allow-io。它们已接入普通同步执行、Shell、async 和 Actor 的受管 MIR 路径；后续已补齐全部 21 个接口的同步 LLVM 原生调用及按需静态链接，见[原生支持与多文件 Actor 边界](../compiler/原生文本JSON与多文件Actor.md)。原生 Actor/async 帧仍待接入。

## Json 值

Json 是编译器保留的非 Copy 值，支持容器、函数泛型、跨 await、Actor 消息和状态。内部编码字段不向源码开放，不能声明同名结构体或用记录字面量构造；通过 std::json 接口构造与访问。外部编码内容在使用时严格校验，未暴露宿主对象指针。CLI 直接输出逻辑 JSON，隐藏内部表示。

| 纯函数 | 返回值与用途 |
| --- | --- |
| parse(String) | Result<Json,String>，校验并规范化文本 |
| stringify(Json) | String，紧凑 JSON 文本 |
| null() / boolean(bool) | Json |
| integer(i64) / unsigned(u64) | Json，精确整数 |
| string(String) | Json，字符串和控制字符正确转义 |
| array(Vec<Json>) / object(Map<String,Json>) | Json |
| get(Json,String) / at(Json,u64) | Option<Json>，对象字段或数组项，缺失/种类不匹配返回 None |
| as_string / as_i64 / as_u64 / as_bool | 对应 Option<T>，不会隐式把字符串、布尔或小数转成整数 |
| is_null(Json) | bool |
| len(Json) | Option<u64>，对象/数组长度 |

上表函数均位于 std::json 命名空间。JSON 语法参照 [RFC 8259](https://www.rfc-editor.org/rfc/rfc8259)。本实现最多 512 KiB 文本、32 层和 65536 个值节点；对象字段按键排序，拒绝重复键（含不同转义表示的同名键）、尾随数据、错误数字、无效转义和孤立代理项。

数字使用精确文本表示，不经 f64 舍入后再回传；大整数、小数和指数可解析/回传。语言目前只提供 i64/u64 提取，不增加浮点算术类型。特殊字符串键也作为普通对象键处理，不会被 serde 内部的数字标记解释。serde_json 1.0.151 负责字符串、数字与序列化，外层有界解析负责深度、重复键和对象结构。

解析/编码结果都是普通类型化值，不是运行远程代码；这些函数保留现有类型、所有权、fuel、内存和截止时间检查。单次纯值操作不可在 Rust 原语内部抢占，因此仍明确限制输入和结构规模。

## 两种可靠帧

| await 接口 | 返回值 |
| --- | --- |
| std::net::tcp_read_frame(socket,max_bytes) | Result<Option<Binary>,String> |
| std::net::tcp_write_frame(socket,bytes) | Result<u64,String> |
| std::net::tcp_read_line(socket,max_bytes) | Result<Option<Binary>,String> |
| std::net::tcp_write_line(socket,bytes) | Result<u64,String> |

长度帧使用四字节大端长度，随后是恰好该长度的负载。长度在分配负载前检查；不把一次 TCP read 当成完整消息。Some(空 Binary) 表示合法空帧，None 表示两帧之间正常 EOF；帧头/负载中途 EOF 返回错误并关闭流。

行帧以 LF 结束，返回值去掉 LF，保留其余字节。空行是 Some(空 Binary)，未读到任何内容的 EOF 为 None，无 LF 的尾行视为不完整协议错误。写行拒绝负载含 LF。两种写接口返回负载字节数，不含四字节帧头或 LF。

单连接保留最多一个 8 KiB 预读缓冲，后续帧、行、raw/exact 操作共用，保证粘包不丢字节；不允许同连接并发两个读或两个写。取消/超时、关闭和公平执行片沿用持久 TCP 规则；部分收发失败关闭流，不重放业务。负载最多 512 KiB，并受更小的 max_bytes 和标准 I/O 预算限制。

## 异步 DNS

`await std::net::resolve(host:String,port:u64) -> Result<Vec<String>,String>` 通过系统名称解析返回可直接传给 tcp_connect 的数字 IP:port，支持 IPv4/IPv6。输出去重，最多 16 个地址，顺序沿用系统结果；host 限 253 个 ASCII 字节，端口 1..65535，不自动执行 IDNA 转换。

名称解析在独立的两个有界工作线程中执行，不占 Actor 工作线程、socket readiness 线程或文件工作线程；结果用原效果票据唤醒。它要求 --allow-io。没有另设缓存、TTL/SRV/TXT、自定义 DNS 服务器或自动连接重试；示例客户端显式逐地址尝试 connect。

系统 resolver 调用一旦进入 OS，当前不能强制中断；超时/取消后丢弃晚结果，准入 permit 保留到后台调用结束，避免不断超时制造无限后台工作。VM 关闭不等待被系统阻塞的 resolver。这是有界资源与晚结果隔离，不是可抢占 DNS 系统调用。

[纯 .cer 端到端示例](../../../examples/json-service/README.md)、[持久 socket 基础](持久TCP与cer服务.md)、[有限验证和后续](../../工程记录/文本帧JSON与DNS-2026-11-15.md)。

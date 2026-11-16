# TLS：服务端与客户端（2026-11-15）

持久 socket 之上加一层 TLS，让纯 .cer 程序既能对外提供 HTTPS，也能作为客户端访问 HTTPS。后端是 rustls（`ring` 提供者，TLS 1.2/1.3），不使用 OpenSSL。

## 接口

| await 接口 | 返回值 |
| --- | --- |
| std::net::tls_listen(address:String, certificate:String, key:String) | Result<u64,String> |
| std::net::tls_connect(address:String, server_name:String) | Result<u64,String> |
| std::net::tls_connect_with_ca(address:String, server_name:String, ca:String) | Result<u64,String> |

`address` 都是数字 `IP:port`。三个接口返回的句柄与明文 socket **完全同型**：后续照常使用 `tcp_accept_or_shutdown` / `tcp_read` / `tcp_read_until` / `tcp_write` / `tcp_close`，**没有任何 TLS 专用读写函数**。把 `tcp_listen` 换成 `tls_listen`、把 `tcp_connect` 换成 `tls_connect`，其余代码不动。

`certificate` / `key` / `ca` 是 **PEM 文本**（不是路径），各上限 64 KiB。

```
let socket: u64 = await std::net::tls_connect_with_ca("127.0.0.1:4050", "localhost", ca_pem)?;
await std::net::tcp_write(socket, std::text::encode_utf8(request));
let head: Binary = await std::net::tcp_read_until(socket, <<13,10,13,10>>, 16384)?;
```

## 信任锚

客户端有两种，区别只在信任谁：

| 接口 | 信任锚 | 用途 |
| --- | --- | --- |
| `tls_connect` | 编译进程序的公共根证书（`webpki-roots`，Mozilla 集合） | 访问公网 HTTPS，不必自己带 CA |
| `tls_connect_with_ca` | 只有调用方给的 PEM 证书 | 私有 CA、自签部署、内网服务 |

公共根集合**每个进程只构建一次**（`OnceLock`），不是每次连接都重新解析。

`server_name` 同时用于**证书校验和 SNI**，所以必须是证书签发给的那个名字或 IP 字面量，而不是你实际拨号的地址——这正是"连 IP 但校验域名"能成立的原因，也让域名不匹配的连接必然失败。

## 握手时机

两个方向语义不同，这一点很重要：

| 方向 | 何时握手 | "成功"意味着什么 |
| --- | --- | --- |
| 服务端 `tls_listen` → `tcp_accept` | **懒执行**：首次 `read` / `write` 时推进 | 只是接受了 TCP 连接，TLS 尚未建立 |
| 客户端 `tls_connect` | **连接过程中完成**：TCP 通后继续驱动握手，完成才返回句柄 | 对端证书已验证、密钥已协商 |

客户端这样定义是为了让"连上了"不骗人：证书名不匹配这类错误在 `tls_connect` 上直接返回，而不是拖到第一次 `write`：

```
InvalidCertificate(InvalidCertificate(NotValidForName))
```

代价是一个必须知道的约束：**本项目服务端是懒握手的，客户端握手需要服务端已经在读**。真实服务 accept 之后立刻 `read`，天然满足；一个 accept 后长期不读的服务会把客户端连接拖到握手期限为止。

握手期间底层 fd 同时注册 `READABLE | WRITABLE`（TLS 握手是双向的）。握手失败（证书、名字、协议版本、收到明文）会让该连接进入 fatal 分支并被关闭，不影响监听器与其他连接。

## 握手期限

从 socket 创建起算，**10 秒**内握手没有完成，该连接被 reactor 直接回收（关闭），不等任何一方超时。

- 没有这个界，对端发几个字节就停住的连接会一直占着 fd 与容量配额，是可直接利用的资源耗尽面。
- 握手一旦完成，期限立即失效——**已建立的空闲连接不会被回收**，keep-alive 照常。
- 期限也算进 `poll` 的等待时长，所以没有任何 I/O 事件的半截连接也会准时被唤醒清理。
- 目前是编译期常量，语言层不可配置。

## 写完成与 flush

TLS 的 `write` 只表示"明文被会话接收"，不等于"字节已上线"。因此写操作在明文写完后再做一次 `flush`，**flush 被 `WouldBlock` 打断时这次写会保持挂起并重试**，而不是报告成功——否则连接关闭时最后一段响应可能留在会话缓冲里丢掉。明文 socket 的 flush 是空操作，两条路径共用同一段代码。

## 证书

`examples/http-service/tls/` 下是 **CA + 服务器证书**两层，全部用脚本生成、仅用于本地示例：

| 文件 | 内容 |
| --- | --- |
| `ca.pem` / `ca-key.pem` | 自签 CA（`CN=ucell test CA`，`basicConstraints=critical,CA:TRUE`） |
| `cert.pem` / `key.pem` | 服务器证书（`CN=localhost`，`CA:FALSE`，`EKU=serverAuth`，SAN 含 `DNS:localhost, IP:127.0.0.1`） |

一开始示例只有一张自签证书（`req -x509` 默认带 `CA:TRUE`），rustls 正确地拒绝了它：

```
InvalidCertificate(Other(OtherError(CaUsedAsEndEntity)))
```

这不是 rustls 苛刻——**把 CA 证书当服务器证书用是真实错误**，浏览器为了兼容会放过，严格实现不会。改成 CA + 叶子两层后，客户端能真正走一次签名路径校验。

## 边界

- 只有**服务端单证书**：没有 SNI 多证书，没有客户端证书认证（`with_no_client_auth`）。
- 客户端**不能**指定受支持的协议版本、密码套件或 ALPN；`tls_connect` 不接受客户端证书。
- 公共根集合是**编译期**快照，不读系统证书库，因此不会跟随系统更新。
- 证书与私钥只支持 PEM；DER 不支持。私钥支持 PKCS#8/PKCS#1/SEC1（由 `rustls-pemfile` 决定）。
- 握手期限固定 10 秒，语言层不可配置；服务端懒握手意味着"accept 后不读"会拖慢客户端连接。
- `Connect` 挂起期间 reactor 以 2 ms 节奏重试（Windows 的 writability 边沿可能早于注册投递，不能依赖它）。
- 明文请求打到 TLS 端口不会被当成 HTTP 应答：实测收到一段 TLS alert 字节后连接关闭，但**不保证立即关闭**。
- 没有会话恢复调优、没有 0-RTT、没有 OCSP stapling、没有 HSTS。
- 原生 LLVM 段不参与 TLS：TLS 在宿主 I/O 线程上推进，与原生计算段无关。

## 验证

**服务端**（`node examples/http-service/smoke-tls.cjs`，脚本临时把配置切到 TLS、跑完再恢复）：

| 检查 | 结果 |
| --- | --- |
| node `tls.connect` 带 `ca` 严格验证握手 | 通过 |
| `GET /` / `GET /health` | 200 / 200 |
| 同连接两个请求（keep-alive 复用） | 通过 |
| `POST /echo` 回显 9 字节 | 200 |
| `servername` 改成证书未签发的名字 | `ERR_TLS_CERT_ALTNAME_INVALID` |
| 明文打到 TLS 端口 | 未被 HTTP 应答，收到 alert 后关闭 |
| `POST /shutdown` | 退出码 0，58 ms |

**客户端**（`node examples/https-client/smoke.cjs`）：纯 .cer 客户端连纯 .cer 服务端，`/` 与 `/health` 都取到正确正文，换成证书未签发的名字后被拒，两个进程都退出 0。

**握手期限**（`ucell-net` 单测，窗口压到 150–300 ms）：半截握手在窗口到期时被关闭且监听器仍可用；已建立的连接空闲超过窗口仍存活。

**公网**：`tls_connect("104.20.23.154:443", "example.com")` 用编译进来的公共根集合完成握手、发出 `GET /`、`parse_response_head` 解出 200——这条验证过但**不在自动脚本里**（依赖外网）。

真实 curl 也验证过：`curl --noproxy '*' -k -i https://127.0.0.1:4050/` 返回 200；`-k` 是因为示例证书由本地 CA 签发。

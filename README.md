# ucell

2026-11-15 **TLS 握手期限与"连接即已握手"**：`tls_connect` 改为握手完成才返回，证书错误在连接阶段暴露；TLS 连接从建立起算有 10 秒握手期限，半截握手会被 reactor 回收，握手完成后期限失效、空闲连接不受影响；`Connect` 挂起期间改为 2 ms 有界重试，不再依赖 Windows 上可能丢失的 writability 边沿。过程中修掉两个真实缺陷：`take().filter()` 静默丢弃挂起的 `Connect`（客户端连接永不返回）、Windows 在 `SYN_SENT` 阶段就报告对端地址导致过早写而拿到 `WSAENOTCONN`（连公网必挂、loopback 看不出来）。`ucell-net` 94 项、三套端到端 smoke 与公网 example.com 全部通过。仍无 Linux 验收（本机 WSL 被安全策略拦截）。[接口](docs/TLS服务端.md)、[开发记录](工程记录/TLS握手期限与连接语义-2026-11-15.md)。

2026-11-15 **TLS 客户端与 HTTP 响应头**：新增 `std::net::tls_connect` / `tls_connect_with_ca`（信任锚是编译进来的公共根集合或调用方给的 CA，`server_name` 同时决定 SNI 与证书校验）与 `std::http::parse_response_head`；`TlsStream` 泛化到任意传输，服务端与客户端共用同一套 socket 原语。纯 .cer HTTPS 客户端连纯 .cer TLS 服务端，严格校验握手、`/` 与 `/health` 正文、名字不匹配被拒三段断言通过，两进程均退出 0；公网 `example.com` 用公共根集合取到 200。修掉三个真实缺陷：远端 `tcp_connect` 在 Windows 上因 `SYN_SENT` 期设 `TCP_NODELAY` 返回 WSAEINVAL 而必然失败（此前只验过 loopback）、示例证书本身是 CA 证书被 rustls 拒绝（`CaUsedAsEndEntity`）、TLS 写完成后 `flush` 被 `WouldBlock` 吞掉导致尾段丢失。仍无握手超时、无 Linux/跨机验收。[直接运行](examples/https-client/README.md)、[TLS](docs/TLS服务端.md)、[开发记录](工程记录/TLS客户端与HTTP响应头-2026-11-15.md)。

2026-11-15 **配置库、HTTP/1.1、服务端 TLS 与分隔符读取**：新增 `std::config` 文本配置（section 扁平键、分层合并、类型化读取）、`std::http` 请求/头部/响应解析、chunked 解码与响应生成、`std::binary::concat`、`std::net::tcp_read_until(_or_shutdown)` 与 `tls_listen`（rustls/ring）。真实 .cer 服务由配置文件决定监听地址与是否启用 TLS，两 Worker 并发 accept，路由、`POST /echo`（Content-Length 与 chunked 多块+trailer）、404/400/413、keep-alive 复用、明文不被 TLS 端口应答、`/shutdown` 68 ms 排空退出（码 0）全部经真实请求验证，HTTPS 用 curl 与 node 双向验证。配置/HTTP 纯函数在受管与同步 LLVM 原生两路径同源通过；workspace 全 feature 测试与 socket 定向测试通过。无性能基准与 Linux/跨机验收。[直接运行](examples/http-service/README.md)、[TLS](docs/TLS服务端.md)、[接口](docs/服务配置与HTTP协议.md)、[开发记录](工程记录/服务配置与HTTP协议-2026-11-15.md)。

2026-11-15 **文本、可靠帧、JSON 与 DNS**：新增纯 UTF-8/hex、Json 值和构造/访问接口，支持 Actor 消息/状态与跨 await；持久 TCP 加入四字节长度帧和 LF 行帧，异步 resolve 使用独立有界池。纯 .cer JSON 服务与 localhost 客户端已实际执行，覆盖拆包/粘包/错误恢复与精确大数回传。12 项定向、构建和 5 个 CLI 执行通过，无性能基准或全量测试；这批纯函数的 LLVM 原生支持仍待完成。[直接运行](examples/json-service/README.md)、[接口](docs/文本帧JSON与DNS.md)、[开发记录](工程记录/文本帧JSON与DNS-2026-11-15.md)。

2026-11-15 **回到 .cer 服务核心能力**：暂停扩展发布工具。新增持久 TCP 监听/连接/多 accept/持续读写/关闭与地址查询，接入现有 async 和 Actor；纯 .cer 固定 Worker 池与共享 Counter、纯 .cer 客户端已实际连通。5 项定向、构建和 6 个 CLI 场景通过，未跑性能基准或全量测试。后续优先协议/JSON/DNS、多文件 Actor 服务和资源/监督/停机闭环。[直接运行](examples/tcp-service/README.md)、[核心缺口与开发记录](工程记录/cer服务核心能力与持久TCP-2026-11-15.md)。

2026-11-15 **命令行多入口与批次热发布**：新增 `ucell publish serve/apply/request`，直接启动多签名入口/多实例服务，协调多节点批次并输出发布阶段。支持连续发布、旧状态保留、终态回执与失败封锁；serve/apply --check 不启动 VM 或网络。7 项定向、CLI 构建和两独立服务进程的 20 个 CLI 场景通过，未跑性能基准或全量测试。持久决定/resume 与跨机验收继续待开发。[直接运行示例](examples/publish-batch/README.md)、[配置说明](docs/命令行批次热发布.md)、[开发记录](工程记录/命令行多入口与批次热发布-2026-11-15.md)。

2026-11-15 **跨 VM 与节点协调热更新**：新增整组在途排队、多 VM 准备/提交/放行，以及已预装签名候选的节点协调协议。全组排空前保留可信后续调用，提交后失败保持封锁；发布权限独立于 Cookie。15 项定向检查、CLI 构建及真实三节点/三 VM 回环示例通过，未跑性能基准或全量测试。当前为宿主库 API 与功能示例，批次 CLI、持久协调恢复和跨机验收仍待完成。[示例](examples/coordinated-release/README.md)、[设计与接入](docs/跨VM与节点协调热更新.md)、[开发记录](工程记录/跨VM与节点协调热更新-2026-11-15.md)。

2026-11-15 **match、async 泛型与整组热发布**：match 分支可等待并携带绑定值，支持 async 函数具体类型实例化；同一 Service 的本地 Actor 与一个 factory 入口的实例池可共同迁移，目录、监督重启和未来创建模板同步更新，新增 --upgrade-spawn。17 项定向检查、四个 CLI 执行场景和三个静态场景通过，未跑性能基准或全量测试。[async 示例](examples/async-match-generic/README.md)、[整组示例](examples/group-hot-update/README.md)、[开发记录](工程记录/match泛型与整组热发布-2026-11-15.md)。

2026-11-14 **async 算式与签名热发布**：支持算式、比较、调用参数及嵌套调用中的 await；本地常驻服务可 `:upgrade`，远程基础根服务可监视签名包，在请求间隙保留状态并切换目录。首批限无 Actor 操作依赖的单 Actor，旧目录请求拒绝；多 Actor/实例池升级仍待补齐。21 项定向检查、四个 CLI 执行场景及三个静态检查通过，未跑性能基准和全量测试。[async 示例](examples/async-expressions/README.md)、[签名示例](examples/signed-hot-update/README.md)、[开发记录](工程记录/async算式与签名热发布-2026-11-14.md)。

2026-11-14 **async 组合与新类型热更新**：补齐 `await` 与 `&&`、`||`、`!` 的短路组合，贯通普通 async、Actor Handler 和 Shell；运行时新增等待中的兼容升级排队，旧回合完成后保留 String、Vec、Map、Binary、用户结构体状态，再切换后续消息。签名发布及远程目录切换仍待接入。[布尔组合示例](examples/async-composition/README.md)、[热更新示例](examples/async-upgrade/README.md)、[开发记录](工程记录/async组合与新类型热更新-2026-11-14.md)。没有跑性能基准或全量测试。

2026-11-14 **回到 1.0 功能开发**：新增 `if await check()`、`while await next()`、`for item in await load()`，已贯通普通 async、Actor Handler 和 Shell。循环条件逐次等待、集合只加载一次；三个 CLI 示例返回 20，常驻 Actor 连续请求为 20、40。本轮没有跑性能基准或全量测试。[示例与运行命令](examples/await-inputs/README.md)。

2026-11-14 **逻辑值校验与串行优化**：消除 VM 聚合校验的重复编码及布局临时分配；七轮远程阻塞 **47,811 → 50,557/s（+5.75%）**，默认 poll +5.09%，并相对回退前正式版 +3.48%。分配约 **77.32 → 35.32 次/往返**。57 项定向及 CLI 嵌套程序默认/System 执行通过，无全量测试；原矩阵低值与波动完整保留。[报告与原始数据](工程记录/远程Actor逻辑值校验与串行优化-2026-11-14.md)。

2026-11-14 **临时分配与跨线程缓冲优化**：回包复用接收缓冲、候选状态免重复深复制、VM 入参复用及宿主大小分流。分配约 **81.32 → 77.32 次/往返**；最终七轮阻塞 +1.20%（区间重叠），16 连接相对上一正式版 **+3.26%**；默认 poll -1.70%，未宣称串行显著突破。115 项定向与 CLI 默认/System 通过，无全量测试。[结果与原始数据](工程记录/远程Actor临时分配与跨线程缓冲优化-2026-11-14.md)。

2026-11-14 **协议等待与分配优化**：有界预读、小 Schema 免临时索引和默认值构造保证，CLI/基准采用 MiMalloc v2。最终七轮阻塞 **43,803 → 49,017/s（+11.90%）**，默认远程 +10.35%、本地 +54.07%；往返分配约 93 → 81 次。16 连接仍下降 2.23%，保留该限制及 v3 回退样本。94 项定向、CLI 默认及 System 回退通过，无全量测试。[最终结果与原始数据](工程记录/远程Actor协议收发与分配优化-2026-11-14.md)。

2026-11-14 **VM 固定开销与 Release 优化**：只读操作数改为借用、普通返回值移交、帧布局在封闭程序准入时检查；Release 启用 ThinLTO/单 codegen unit，Rust 参考程序使用同一配置。保留全部协议和预算规则。233 项相关检查通过，无全量测试；新旧配对、三语言及定位数据见[记录](工程记录/远程Actor固定开销与Release优化-2026-11-14.md)。

2026-11-14 **回复 credit 与 Ref 匹配增量**：完成结果直接持有回复 custody，减少独立 Arc 分配；请求保持共享托管，Ref 表使用 Entry 注册/匹配。单条提交栈数组方案出现阻塞回退，已撤回。62 项 RPC/Reactor 定向检查通过，未跑全量；最终测量、负样本和三语言对照见[记录](工程记录/远程Actor回复托管与单条提交优化-2026-11-14.md)。

2026-11-14 **阻塞路径与尾延迟增量**：协作接收在目标就绪并完整消费当前 read 后返回，下一次先处理保留就绪；补齐多消费者所有权/回退，VM 每 slice 复用函数引用、类型帧单缓冲编码、每生产者复用同步批量回执。最终五轮原 poll 远程 **+2.97%**、阻塞 API **+2.44%**；单连接对回退前构建 15 轮 p99 **111.5 → 107.0µs**，区间重叠，本次未再现持续回退。跨语言轮换阻塞约 41,418/s、Rust 简化 TCP 78,295/s，原矩阵波动及全部不利样本保留。103 项定向及 CLI 构建通过，无全量测试。[完整结果](工程记录/远程Actor阻塞路径与单连接尾延迟优化-2026-11-14.md)、[设计](docs/远程Actor阻塞等待与批量回执复用.md)。

2026-11-14 **结果等待、VM 与编码增量**：标量校验直接检查逻辑标签；Schema Reader 直接验证规范顺序，删除重复重编码和请求二次哈希，保留 checksum/协议字节。原接口五轮配对远程 **+3.03%**、本地 **+6.44%**；新增消费式 `Pending::wait` 在独立同 exe 等待对照中提高 **10.14%**，不混入原三语言矩阵。98 项相关检查及 CLI 构建通过，无全量测试。[完整结果](工程记录/远程Actor结果等待与VM编码优化-2026-11-14.md)、[设计](docs/远程Actor结果等待与规范编码.md)。

2026-11-14 **串行协作接收**：单 peer 串行阻塞接收由业务线程驱动协议 I/O，检测到流水线则退回后台批量路径，忙碌时后台接管。最终五轮配对远程动态 Actor **+6.64%**，p99 **62.5 → 56.4µs**；单连接流水线 +0.78%（基本持平）、16 连接 +2.01%。探针对照的业务队列 unpark 约 5.5 万次降到 0。56 项定向及 CLI 构建通过，无全量测试。[完整测量](工程记录/远程Actor协作接收与串行调用优化-2026-11-14.md)、[设计](docs/远程Actor协作接收.md)。

2026-11-14 **交接与唤醒增量**：专用有界接收队列、锁外定向唤醒、完成提示与取消清理、共享节点名及内嵌单条发送回执。最终配对：单连接 echo **+4.48%**、16 连接 **+3.10%**；远程动态 Actor 五轮仅 **+0.33%（基本持平）**，串行 Rust 差距尚无明显突破。原三语言矩阵 ucell 31,069/s、Rust 简化 TCP 76,584/s。52 项定向和 CLI 构建通过，无全量测试。[完整结果](工程记录/远程Actor交接唤醒与请求开销优化-2026-11-14.md)、[设计约束](docs/远程Actor有界交接与唤醒.md)。

2026-11-14 **接收与生命周期优化**：完整帧立即分派，合并租约/心跳/credit 检查，结果与取消共享单次完成对象，移除写回执锁包装和固定帧头临时分配。最终新旧交替 A/B：远程动态 Actor **+5.64%**，单连接 echo **+10.70%**，16 连接 echo **+22.13%**；单连接也超过回退前构建 **11.28%**。原参数三语言矩阵中 ucell 远程 30,197.73/s、16 连接 399,135.03/s，仍低于 Rust 简化 TCP。44 项定向及 CLI 构建通过，无全量测试。[完整结果与原始数据](工程记录/远程Actor接收与生命周期优化-2026-11-14.md)、[实现说明](docs/远程Actor接收分派与完成对象.md)。

2026-11-14 **远程 Actor 空闲连接写优化**：串行小帧允许提交线程做一次非阻塞 TCP 写，短写/拥塞交回 Reactor，保留顺序、精确失败分类与全部预算。删除重复 packet 编码，gather-write 改用栈描述符；最终新旧交替配对远程 Counter **24,517 → 29,079 次/s（+18.60%）**，p99 **90.8 → 63.2µs**；单连接 echo 配对略降 1.62%。同负载三语言复测 ucell 远程 **28,510.74 次/s**，16 peer echo **320,052.39 次/s**。Rust 简化 TCP 仍明显更快，新增保留完整协议的原生加法诊断区分传输与 VM 开销。见[结果、配对样本与剩余瓶颈](工程记录/远程Actor空闲写优化-2026-11-14.md)、[实现说明](docs/远程Actor空闲连接非阻塞写.md)。未跑全量测试。

2026-11-14 **远程 Actor 线程交接优化**：空闲串行管线异步直提交 Reactor，合并 credit 通告；并发流水线保留批量路径，避免拆成单帧。冻结前后 Release 交替三轮，远程 Counter 中位 **12,815 → 23,572 次/s（1.84×）**，p99 **170.0 → 104.6µs**；本地约 20.6 万/s，基本持平。MIR 复用代码 pin/live-register 总账，并减少常见 Phi 堆分配。仍为握手认证的 Actor TCP v6，窗口/背压/Ref/失败语义保留。见[正式复测、三语言对照与范围](工程记录/远程Actor线程交接与MIR优化-2026-11-14.md)、[实现说明](docs/远程Actor直提交与credit合并.md)，未跑全量测试。

2026-11-13 **动态 Actor 优化与原生 TCP**：移除逐调用的代码验证/克隆、缓存不可变执行环境，阻塞 Session 先执行有限首片，指令复用寄存器成本账本。原负载复测本地 5.81 万 → **19.75 万次/s（3.40×）**，p99 38.7 → 8.2µs；同轮 Erlang gen_server 76.66 万/s。远程约 1.17 万/s、波动仍大，16 peer 网络 echo 29.55 万/s。节点切换为 **Cookie 仅握手认证 + 自有 Actor TCP v6**，保留 Ref/credit/重连等语义，移除逐帧 HMAC 和重复消息头；两端需同时更新。42 项定向、13 项 CLI 静态及 24 组 × 3 次基准通过，未跑全量。[完整结果与剩余瓶颈](工程记录/动态Actor与原生TCP优化-2026-11-13.md)、[实现说明](docs/动态Actor准备缓存与原生TCP.md)。下列 v5/HMAC 与旧性能描述为历史记录。

2026-11-13 **Rust/Erlang 同机实测对照**：相同本地加一业务，Rust std 通道约 90.64 万/s、Erlang gen_server 约 77.47 万/s，ucell 动态 VM 约 5.81 万/s；远程 gen_server 约 1.90 万/s、Rust 简化 TCP+HMAC 约 5.86 万/s、ucell typed RPC→VM 约 1.07 万/s。另有共同 TCP 协议/客户端的 1/4/16 连接普通/HMAC 对照。保障与协议差异已分开注明，不能当作语言排名；当前动态 Actor 路径仍需重点优化。[完整结果与原始数据](工程记录/Rust-Erlang-ucell性能对照-2026-11-13.md)。

2026-11-13 **多 peer 吞吐优化并复测**：稳定 1..4 Reactor 分片、就绪方向跟踪、小帧聚集读取、credit/业务写合并及广告窗口配套 Incoming 槽已接入。相同 Release 负载下，16 peer / 1KiB / 每 peer window8 的本轮前后中位吞吐 9.26 万 → 26.07 万 RPC/s，p99 1.99ms → 0.69ms；10 秒持续采样约 26.58 万/s。Cookie/HMAC、credit 和共享字节预算保留。当前仅本机 loopback，CER 远程仍约 1.06 万/s；22 项定向及 13 项 CLI 静态通过，未跑全量。[完整对照与限制](工程记录/多节点吞吐优化-2026-11-13.md)。

2026-11-13 **Release 性能基线实测**：当前动态 CER 常驻 Actor 本地约 5.88 万次/s、远程约 1.09 万次/s；节点 64B RPC / window16 / batch8 约 8.53 万次/s，同负载 batch1 约 2.63 万次/s。来自本机 Cookie/HMAC loopback 的 3 次采样中位数，共核对 280 万次请求/回复，不能当作 AOT 或跨机成绩。已保存[完整口径、p99 与原始数据](工程记录/节点与Actor性能基线-2026-11-13.md)，新增[一键复跑脚本](scripts/node-performance-windows.ps1)。多 peer 聚合未线性扩展，后续按基线定位；未跑全量。

2026-11-13 **节点共享 Reactor**：RPC 的所有已握手 socket 交给单个非阻塞 Mio owner；删除每 peer 读线程，保留逻辑发送/流控线程。接通公平分轮、部分帧/批次期限、精确写入前缀、重连与关闭唤醒；发送 payload 移交与接收 allocation 复用减少复制/分配。Cookie 明文 TCP、UCELRPC5 和现有流控规则不变。17 项定向库级、13 项 CLI 静态及相关编译通过，未跑全量或跨机/性能验收，未宣称性能提升。见[说明](docs/节点共享Reactor与缓冲区移交.md)与[路线图](工程记录/核心路线图.md)，下列 Reactor 待办以本增量为准。

2026-11-13 **签名远程创建与进程组**：预安装签名源码入口、release pin/白名单/配额、Init 就绪后发布、多实例常驻池和精确 VM 唤醒绑定已接入；源码新增 remote_spawn/start/stop 与组查改，默认只读组支持断线后重查活实例。当前 UCELRPC5，继续 Cookie 明文 TCP，两端需更新。相关编译、13 项定向库级和 13 项 CLI 静态检查通过，未跑全量、CER 多进程或跨机/性能验收。见[说明](docs/签名远程创建与进程组.md)、[示例](examples/remote-spawn/README.md)及[1.0 清单](工程记录/核心路线图.md)。下面保留历史增量，旧协议/待办以本条为准。

2026-11-13 **可靠监视与远程双向链接**：新增 monitor_node/node_down/demonitor_node、RemoteMonitorRef 与远程监视，以及 link_remote/unlink_remote/receive_remote_exit；保留通知槽独立于诊断日志，取消领取可恢复，旧 session 不迁移。常驻根绑定与 trap_exit/退出传播、空闲根停止和有界终态写回已接通；静默 peer 的读取消也补齐。当前协议 UCELRPC4，两端需更新。必要编译、14 项 CLI 静态与 12 项定向检查通过，未跑全量、CER 服务或跨机/性能验收。见[监视](docs/可靠节点监视与远程Actor监视.md)、[链接](docs/远程链接与退出信号.md)及[1.0 清单](工程记录/核心路线图.md)。下列旧增量的 monitor/link 待办和协议版本以本条为准。

一门实验性的原生 Actor 语言，配套签名单文件打包与版本化热升级运行时。设计依据：仓库根目录的 v2.2 中文计划书。

2026-11-13 **连接重建、credit 与批量发送**：管理线程默认自动重连，保留当前节点/Actor 状态与导出，全部旧请求/引用按 session 隔离、不重放。UCELRPC3 接请求/回复独立滚动窗口和接收 custody，避免双向调用共用额度死锁；写线程有界批量聚集写，逐帧区分已写、部分未知和未发送。CLI、NodeInfo、常驻服务与有界事件日志已衔接。编译、16 项静态与 8 项定向库级检查通过；未跑全量、CER 服务或跨机/性能验收。两端需一起更新 v3；下一项为节点监视和远程 Actor 语义。见[说明](docs/节点重连流控与批量发送.md)、[记录](工程记录/节点重连流控与批量-2026-11-13.md)。下列旧增量的待办以本条为准。

2026-11-13 **节点心跳、事件与发现租约维护**：RPC 包装升级 UCELRPC2，接独立 Ping/Pong、匹配挑战、超时与一次性 NodeUp/Down；新增 node_info/NodeInfo 和诊断 Handler。管理线程非阻塞观察本机租约，失联后上限指数退避重新登记，保持当前节点身份/端口。远程完成通过合并 Wake 唤醒 VM 控制面，新回执也安排即时维护；serve-node 通过确认式 attach 复用自己的节点上下文，Handler 可读状态和发远程请求。新增注册/节点 NDJSON 事件，保持 Cookie 明文 TCP、不重放。工作区/相关目标编译及正反向静态检查通过；未运行节点、故障或测试，重连与 credit/正式 Reactor 仍待续。见[说明](docs/节点心跳事件与租约维护.md)和[开发记录](工程记录/节点心跳与维护-2026-11-13.md)。

2026-11-13 **内网 TCP 跨机配置与发送路径**：新增 node-listen/node-advertise/peer-discovery，分离本机登记与对端查询；ucell-noded 可显式开放远程只读发现，注册仍走 loopback，Cookie 业务连接保持明文。通配监听必须通告具体地址，端口 0 填入真实端口，重查身份/地址/租约代际。继续把单帧头/体改为聚集写，serve-node 入站改为队列唤醒。IPv4/IPv6、原同机及六类拒绝入口静态通过，相关目标/工作区编译通过；未启动服务、网络或测试，尚未测量性能。见[说明与进度表](docs/节点跨机TCP与地址发现.md)、[双机示例](examples/remote-ref/lan.md)和[本批记录](工程记录/跨机TCP与传输路径-2026-11-13.md)。

2026-11-13 **远程 Actor 与 Ref 请求源码**：新增 RemoteRef、remote/remote_request、node_name/nodes，远程回复进入原 Ref/receive 邮箱；接通节点数据面独占交接、有界独立收发线程、完整类型目录与连接/地址代际校验。新增 serve-node 专用常驻端点、显式 Handler 白名单和逐请求预算/报告隔离，支持普通 Owned 聚合的规范 wire。当前 CLI 仅同机显式对端，Cookie 不加密，心跳/重连、远程监视/链接与 TLS 继续开发。Cargo 与正反向静态检查通过，没有启动 daemon/节点/业务或运行测试，既有集中验证不覆盖本批。见[说明](docs/远程Actor与Ref请求.md)、[示例](examples/remote-ref/README.md)和[记录](工程记录/远程Actor与Ref-2026-11-13.md)。

2026-11-13 **启动回调、就绪与退避**：新增 supervise_start、child_ready/ChildInfo 和 supervision_backoff。初始化返回 Ok(true) 后才开放业务准入和名字查询；失败、超时、父取消与组关闭接入原生命周期，自动重试采用有上限的指数延迟/抖动，复用原请求预算及截止。初始化回执、待重启任务、关闭实例和报告投递均计入请求收尾，避免跨请求混入输出。Manager 十个 Handler、授权 I/O 与拒绝入口通过静态检查，工作区及嵌入编译通过；本增量未运行回调、重启、I/O 或测试。见[启动与退避说明](docs/Actor启动回调与重启退避.md)及[示例](examples/actor-lifecycle/startup.cer)，原集中运行记录不覆盖此增量。

2026-11-13 **managed 组监督与子实例管理**：新增 supervision 的 one_for_one/one_for_all/rest_for_one、固定父组配置和整批滑动窗口预检；逆序关闭旧实例/子树，按创建顺序构建并统一发布替代实例，temporary 与既有未运行规格不会被自动复活。继续接入 child_status、terminate_child、restart_child 和 SupervisionInfo，手动重启也计入原额度；serve 增加组/批次计数。新示例使用隐式挂起和 Ref/receive，十个 Handler 及 Rust 嵌入源码通过编译/静态检查，本批未执行业务、组重启或测试，既有集中验证不覆盖此增量。见[组监督说明](docs/Actor组监督与子实例管理.md)。

2026-11-13 **集中修复与运行验证**：工作区全部 feature 的 1,227 项测试、严格 Clippy、原生 O0/O2 共 70 次执行及签名/异步热升级示例通过；新增动态门禁核对 19 个进程的结果、Ref 接收、Actor 生命周期、Shell 和常驻服务状态。LLVM 生成省略无用堆运行库并复用 MIR。下方“仅编译/未运行”为前批历史记录；本轮具体范围及未验收边界见[验证记录](工程记录/集中修复与验证-2026-11-13.md)。

2026-11-13 **Ref 与选择性接收**：新增通用 `Ref`/`make_ref()`、返回 Ref 的 request，以及 `receive(ref, 回复schema, timeout)` 和 post；新动态源码不需要写 await/async。关联 Ref 与消息种类 tag 分开，邮箱保留全局/每 Ref FIFO，精确 Ref 走期望 O(1) 索引，领取取消恢复原位、交付确认后才摘除。编译与静态检查通过，运行回归仅编译。旧 await 路径仍保留迁移兼容，完整模式接收、Shell/原生/远程 Ref 尚未接通。见[说明](docs/Ref与选择性接收.md)与[示例](examples/receive-ref/README.md)。

2026-11-13 **异步控制流**：解释执行的普通 async、VM Actor 和 Shell 接通 if/else、while、集合 for、嵌套块中的 await，以及提前 return、break/continue。共享有界控制流图、词法类型推导与跨边活跃值分析，两种帧协议校验显式恢复目标和分支槽；循环不增加 async 调用深度。集合仍按独立快照迭代，预算/票据跨循环累计。工作区与新增回归源码已编译，动态 main/Actor、项目、Shell 和模块静态检查通过；运行回归留待集中验收。见[说明](docs/异步控制流.md)、[示例](examples/async-control/README.md)和[开发记录](工程记录/异步控制流-2026-11-13.md)。

2026-11-13 **异步局部类型推导**：普通 async 函数、async Actor Handler 和 Shell helper 支持省略顶层 let 的类型，包括 `let result=await helper();`。复用 HIR 检查和已声明的函数签名，保留类型错误及 Owned 移动检查；修复未标注 await 标量结果被误当作 Owned 的问题。工作区全部目标编译及静态入口检查通过，未执行 CER 或运行验收。见[示例](examples/async-inference/README.md)和[开发记录](工程记录/异步局部推导-2026-11-13.md)。

2026-11-12 **Actor 生命周期连续增量**：接入 ActorExit、MonitorRef 与 monitor/down/demonitor、link/unlink 和显式 exit；新增 ChildRef、supervise/child/unsupervise，支持 one-for-one、三种重启策略、窗口强度限制及父退出清理。源码子实例执行错误关闭，已观察/监督的 send 错误进入退出链路，取消/配额错误保持请求级清理。继续加入 register/unregister/whereis、退出自动注销、trap_exit/receive_exit 类型化有界信号队列，以及 serve :info 计数和根异常原因。四类示例和 Rust 嵌入源码已静态编译，未执行退出/重启或服务验收；组监督策略、通用 receive、远程信号和热更新继续开发。见[生命周期、监视与监督](docs/Actor生命周期监视与监督.md)和[示例](examples/actor-lifecycle/README.md)。下列为前批次记录，生命周期待办以本条为准。

2026-11-12 **Shell 源码增量**：`ucell/ucellc shell` 保存类型化绑定和同步/普通 async 函数及类型定义，支持顶层 `await`、定时器、赋值、集合修改、失败不提交、多行输入与 JSON。`--module-root` 与 `:load`/`:reload`/`:modules` 在模块图和现有定义检查通过、保存绑定类型兼容后才一起替换，失败保留旧快照。异步分段也使用独立绑定列表，允许 64 个绑定加单独结果，跨 await 累计内存/执行预算；`--check` 只做静态检查，不执行 CER 或定时器。详见 [Shell 说明](docs/Shell交互会话.md)与[示例](examples/shell/README.md)。仅编译与静态检查，尚未运行验收。

2026-11-12 **常驻 Actor 服务源码**：新增 `ucell/ucellc serve FILE --actor NAME`，源码编译一次，逐行接收 Handler 常量调用并逐条返回 JSON；根与子 Actor 状态跨请求保留，每请求重新分配共享 fuel/输出与截止，失败时清理本请求帧和等待，不能静止则关闭会话。新增 `await self(Actor)` / `await stop(ref,Actor)`，接通准入封口、当前回合收尾与实例回收；提供常驻 Plan/Session 嵌入 API 和不启动 VM 的 serve --check/--request。编译与静态检查通过，未启动服务或执行程序；监督、Shell、远程 Actor 与完整部署链路继续开发。见[常驻服务与请求隔离](docs/常驻Actor服务与请求隔离.md)和[示例](examples/resident-service/README.md)。以下为此前批次记录，待开发项以本条为准。

2026-11-12 **语言内本地 Actor 源码**：新增 ActorRef<Actor>、await spawn(Actor)、await send(ref,Actor::Handler(...)) 和 await call(...)，复用名义类型和消息校验。run/eval 接入有界本地控制线程、运行时/类型引用栅栏、同步等待环拒绝与结果背压保留；根完成后处理已接受消息再关闭，组内共享 fuel/输出与总 deadline。新增 --max-actors/--mailbox-capacity，子 Actor 的 I/O 同样要授权。编译及静态检查通过，未执行程序；常驻端点、预算续期、监督和远程 Actor 继续开发。见[本地 Actor 与消息调用](docs/语言内本地Actor与消息调用.md)。

2026-11-12 **async 调用链与输出源码**：新增可达 async 函数调用图和显式父帧，run/eval、Actor 及动态项目可自动执行普通 async callee，整条链共用 fuel、deadline、深度/逻辑内存与原 CodeImage。async 段和同步 helper 支持四种 print，输出按调用缓冲并受 --output-bytes 限制；Call::report 保留该次调用自己的统计与输出，动态 JSON 不读取可能被后续消息覆盖的数据。compile_external 保留显式宿主效果，低级 Frame::new 仍只产生外部意图。编译及静态入口检查通过，未执行程序，见[异步调用链与输出捕获](docs/异步调用链与输出捕获.md)。

2026-11-12 **动态 async / Actor 入口源码**：run/eval 自动识别 async main，eval --async 支持带顶层 await 的片段，--actor/--handler/--arg 直接调用一次源码 Actor；--allow-io 显式启用前批文件/TCP driver。async main 复用无状态私有 Actor owner，接入累计 fuel、深度/逻辑内存、默认 30 秒截止、取消和 JSON 统计；动态多模块 main 也允许 async。新增 --check 只编译、验证并报告结果类型，不启动运行时或业务 I/O。本批静态入口检查与 Cargo 编译通过，未执行程序；普通 async callee、async print、多 Actor 常驻和 Shell 继续开发。见[动态异步与 Actor 调用](docs/动态异步与Actor调用.md)。

2026-11-12 **异步文件与 TCP 源码**：新增 std::fs::read/read_text/write/write_text 和 std::net::tcp_exchange，返回类型化 Result。宿主用 Service::attach_with_io 显式启用，文件进入有界工作池，TCP 进入一个 Mio 非阻塞 Reactor，结果自动回到原 Actor 等待；加入总量/数据额度、取消、截止、背压保留和关闭清理。TCP 首版限定数字 IP 的单请求/EOF 响应，普通 run/eval 尚未启动 Actor/async。Cargo 编译和新增 5 个 Handler 的静态 lowering 通过，未执行文件/网络示例，详见[标准库异步文件与 TCP](docs/标准库异步文件与TCP.md)。

2026-11-12 **async Actor 自动调度源码**：新增 scheduled_actor::Service，复用 VM Scheduler/WaitRegistry，接入内建 `await std::time::sleep_ms(u64)` 与专用时钟唤醒；等待退出 worker 队列，保留回合独占和成功后整体提交。补齐调用取消、VM/service 关闭、精确等待撤销，以及一次性类型化宿主效果回执和结果背压。普通 run/eval 的 Actor 启动、真实 Reactor I/O 与监督接入继续开发。仅做 Cargo 编译衔接，示例未运行，详见[自动调度与定时器](docs/异步Actor自动调度与定时器.md)。

2026-11-12 **可暂停调用与 async Actor 源码**：Actor VM 与普通 async 段可调用具体同步 helper、嵌套调用和递归，使用共享深度/逻辑内存预算的 SSA 调用帧；新增 async Actor 计划及显式驱动的有界队列，等待期间不重入、成功后整体提交状态，支持逐请求 options、取消/关闭和回合间 additive 升级。自动 Scheduler/Reactor/监督接入、泛型 helper 和原 native ABI 继续开发；含 helper 的帧暂不导出 checkpoint。本批只编译衔接，未运行示例。详见[可暂停调用与异步 Actor](docs/可暂停调用与异步Actor.md)。

2026-11-12 **Owned Actor / async 源码增量**：新增逻辑值编码，接通 String/Vec/Map/Binary/用户类型的同步 Actor VM 消息、状态、返回及集合循环/推导式；普通 async 函数新增 Owned 局部跨顶层 await 的分段帧、一次性请求与类型化恢复。补上终结/取消的值释放、帧逻辑预算与进程内暂停帧的精确容量保存。原 native ABI、async Actor Handler、普通 helper 调用与自动 Reactor I/O 仍待开发；本批仅 Cargo 编译衔接，示例未运行。入口见[Actor 与异步 Owned 值](docs/Actor与异步Owned值.md)。

2026-11-12 **1.0 功能开发增量**：无约束泛型函数的 T 扩展到 String/Vec/Map/Binary 与已声明用户类型，并可从明确返回上下文推导；加入 Map remove/clear/is_empty、Binary concat/slice/extend/clear 和字节范围快照。新增 `ucell-eval`，以 Typed MIR 直接执行普通同步函数、调用栈与循环，捕获输出并提供累计预算；`ucell run/eval/run-project` 与 `ucellc` 同名入口支持 stdin/JSON，不调用 clang，旧 AOT 自动运行改为 `ucellc run-native`。示例见 `examples/generic-owned/`、`examples/collection-basics/`、[动态执行入口](examples/dynamic-execution/README.md)。本批仅做 Cargo 编译衔接，未执行这些程序；泛型 struct/enum、Shell、Actor/async 新类型集成仍待开发。

2026-11-12 **分布式节点源码**：基础节点、互联、远程消息和监控纳入 1.0。NodeName/实例身份、独立 `ucell-noded`、PeerConnection、远程 mailbox 与发现 CLI 之后，现已加入 LocalDev NodeManager 串联注册租约、监听/握手、会话事件和投递；支持显式连接、接收路由、断开及完整 shutdown 报告。仍限定回环/管理线程，TLS/mTLS、heartbeat、自动重连、Reactor 和语言远程接口继续推进。工作区 Cargo 编译衔接通过，未启动服务或执行测试，详见[分布式节点与发现](docs/分布式节点与发现.md)。

2026-11-12 **三类推导式源码批次**：加入 Erlang 风格 `[表达式 || 限定条件]`、`#{键 => 值 || 限定条件}`、`<<字节表达式 || 限定条件>>`，分别构建 Vec、Map 与 Binary。支持有序多生成器、bool 过滤、Map 键值生成器与 Binary 单字节生成器；Map/Binary 同时加入普通字面量、基础构建/查询及引用计数路径。示例见 `examples/comprehensions/`。工作区 Cargo 编译衔接检查通过；首版限定整字节和简单名字生成器，Map 使用线性查找；本批仍待集中调试，未运行测试、Clippy 或原生验收。

2026-11-12 **集合 for 源码批次**：新增 `for item in iterable { ... }`，支持数组、切片、Vec 和 `_` 丢弃绑定。进入时只求值一次并保留集合快照，Owned 元素按值保留，可独立修改或消费；原集合可继续修改，当前遍历保持初始内容与长度。支持嵌套循环、break/continue、return 与 `?`，并接入多文件项目和 scalar 泛型类型推断。新增 `examples/for-collections/`，扩展 `examples/owned-project/`。工作区 Cargo 编译衔接检查通过；本批继续先开发、后集中调试，未运行测试、Clippy 或原生验收。

2026-11-12 **多文件新类型源码批次**：静态项目链接器扩展到 struct/enum、堆 String、Vec、数组/切片与递归 Option/Result。顶层声明默认导出，通过显式 import 使用短名或 `app::model::Document` 全限定类型及枚举构造/模式；不同模块的同名类型保留各自身份，缺失导入与歧义名称给出诊断。所有模块合并为同一编译单元，继续使用现有类型/所有权检查和 MIR/LLVM。新增 `emit-project-mir` 与 `examples/owned-project/`。工作区 Cargo 编译衔接检查通过；本批继续先开发、后集中调试，尚未运行测试、Clippy 或原生验收；这是单镜像静态链接能力。

2026-11-12 **字符串编辑源码批次**：继续增加 `str_push`、`str_insert`、`str_remove_range`、`str_replace_range`、`str_truncate`、`str_clear`，支持 String 本地变量、Owned 字段及 Vec 元素中的嵌套字符串。新增 contains/starts_with/ends_with/find/is_empty 查询；位置采用 UTF-8 字节偏移，编辑检查字符边界，查找支持内嵌 NUL。修改采用独立堆快照，允许自身作为只读文本来源。示例见 `examples/string-editing/main.cer`。工作区 Cargo 编译衔接检查通过；本批继续先开发、后集中调试，未运行测试、Clippy 或原生验收。

2026-11-12 **功能源码推进**：struct/enum 可包含堆 String、Vec 和其他 Owned 聚合，`Vec<T>` 可保存这些 Owned 值及嵌套 Vec；增加通用只读 `clone(value)`、`vec_extend`、`vec_truncate`、`vec_reverse`、`vec_swap`、`vec_is_empty`。集合修改支持 `doc.tags` / `library[i].tags` 等稳定嵌套位置，索引只求值一次；原生引用计数补齐 Owned 元素复制、覆盖及最后一个 Vec 引用的析构。示例见 `examples/owned-values/main.cer`。当前仅通过工作区 Cargo 编译衔接检查，仍是待集中调试源码批次，未运行测试、Clippy 或原生验收；以下历史验证数字不覆盖这些改动。

2026-11-11 **功能源码检查点**：新增 owned `Vec<T>`，包含构造/容量、扩容、增删、弹出、清空、克隆、索引及范围快照；`String` 改为堆存储并加入显式克隆和 `+`，解除 240 字节限制，以 16 MiB 单对象数据额度约束分配。MIR 新增所有权计划，LLVM 接入引用计数、循环槽覆盖释放与函数正常退出清理，内建 Option/Result 递归管理堆载荷。示例见 `examples/dynamic-values/main.cer`。按当前开发安排，本轮仅通过 `cargo check` 衔接编译，**未运行测试、Clippy 或原生验收**；下面 1154 项测试等结果属于上一检查点，不能作为新堆实现的验收。

上一验证检查点：**固定数组、独立快照切片与有界字符串操作贯通原生执行**，并与 struct/enum 共用递归 Typed MIR。`examples/collections/main.cer` 实际输出 `sum=8; 你好`，内嵌 NUL 输出有精确字节验证。当时 String 上限为 240 个 UTF-8 字节；Windows 工作区 **1154 项测试、0 失败**，Clippy 通过；原生门禁 **35 个用例 × O0/O2，共 70 次执行**（含 12 次预期边界陷阱），九个精确输出用例通过。精确边界见[语言规范](docs/语言规范-v0.1.md)和[当前开发路线](工程记录/核心路线图.md)。

状态：早期原型，未生产就绪。2026-11-08 当天，工作区 `cargo test --workspace --all-features` 通过 **1060 个测试、0 失败**，`cargo clippy --workspace --all-targets --all-features -- -D warnings` 无告警；并且在 Windows 上装了 clang 23.1.4 之后，原生链路真的能跑：`compiler-native-windows.ps1` 在 O0/O2 下执行 25 个用例，26 个带 `main` 的示例与 3 个多文件项目全部构建并运行，9 个验证脚本全部退出码 0 —— 包括同一条 TCP 连接上的签名原生 Actor V1→V2 升级，以及原生 GuestAsyncV1 await/恢复（结果 43）。语言**第一次能产出真实输出**：`String`、`print`、`print_i64`、`print_u64` 与 `print_bool` 下沉为模块级 NUL 结尾常量与 libc `printf`（[记录](工程记录/文本输出实施-2026-11-08.md)）。Linux、基准测试、TLS、用户自定义 `struct`/`enum` 与完整 VM 验收仍待完成。下面"仅源码"的历史小节描述的是更早的检查点。

手动复验：`./scripts/gate-windows.ps1` 一键跑完 CI 的全部内容（`-SkipNative` 只跑测试与 lint，不需要 clang）。
CI 现在在 push/PR 时自动执行测试、`clippy -D warnings` 与 9 个原生脚本，见 `.github/workflows/runtime-s0.yml`。
改动与验证边界见 [本轮 workspace + 原生验证记录](工程记录/工作区验证-2026-11-08.md) 与 [编译器验证记录](工程记录/编译器验证-2026-11-08.md)。

## 文档结构

文档按性质分三处，全部使用中文文件名：

| 目录 | 内容 | 入口 |
|---|---|---|
| `docs/` | **语言设计**：语法、类型系统、编译器与 MIR、LLVM 代码生成、异步与续延、Actor 运行时、热升级、原生 ABI 与打包 | [文档索引](docs/README.md) |
| `工程记录/` | 开发进度、验证结果、代码审查与单次实施记录（不作为设计依据） | [工程记录](工程记录/README.md) |
| `基础设施实现/` | 与语言语义无关的实现细节：通信协议与传输、平台 IO 驱动、持久化归档 | [基础设施实现](基础设施实现/README.md) |

上层设计依据仍是仓库根目录的 `ucell_新编程语言_技术设计与开发计划书_v2.2.md`。

## 当前开发方向：编程语言本体优先（2026-11-02）

**开发路线：[工程记录/核心路线图.md](工程记录/核心路线图.md)**

当前按顺序推进：**.cer 编译器（语法、泛型、类型系统、错误处理、LLVM）→ Actor 运行时与高并发 → 单文件热更新 → 系统性能优化 → 标准库生态**。

已删除 `ucell-postgres-authority` 与 `ucell-provider-sql` 两个 SQL 特化包（以及对应配置、测试和文档）。**ucell 语言核心、Actor 默认运行、消息传递和热更新不依赖 PostgreSQL、SQL 或远端数据库**；数据库未来只作为可选的标准库驱动。早期强持久化/日志对账实验不再阻塞核心语言开发。

本次的核心源码变化包括均摊 O(1) 的带标签选择性接收邮箱、非 unit 函数全路径返回校验、checked 数字字面量解析；另外增加同步标量 `fn id<T>` 类型推断/LLVM 单态化，以及通过 `ucellc check-project`、`ucellc build-project` 构建的多文件 `module/import`。对应示例见 `examples/generic-scalar/` 和 `examples/module-project/`。所有这些仍是未运行验收的源码原型。



## 模块

- `ucell-runtime`：类型化 Actor ID/地址、有界 FIFO 邮箱与协作式 worker 线程。
- `ucell-schema`：带稳定编号字段的规范有界状态值。
- `ucell-code-lifetime`：已钉住 CodeImage 注册表与带守卫的回收。
- `ucell-upgrade`：影子状态迁移与最小发布协调器。
- `ucell-release`：带 prepare/activate/migrate/retire 的已验证原生发布管理器。
- `ucell-abi`：原生 handler/迁移用的临时 C ABI。
- `ucell-loader`：带 SHA256 校验与代码钉住的可信原生 `.dll`/`.so` 加载器。
- `ucell-arb`：确定性签名 ARB 原型，**不是**已冻结的规范 CBOR v1。
- `ucellc-lexer/parser/hir/effects/ownership/mir/llvm/cli`：保守的静态语义、CFG MIR 与受限标量 LLVM AOT。
- `examples/hello/main.cer`：LLVM 标量子集演示。
- `examples/hot-upgrade-player/main.cer`：Actor 语法演示（仅语法）。
- `examples/native-guest`：V1/V2 Rust cdylib C ABI 模块。
- `examples/native-hot-upgrade`：签名 ARB + 原生加载器 + 同一条 TCP 连接上的迁移（仅源码）。
- `examples/actor-counter`：Rust Actor 运行时演示。

原生 clang 构建示例：

    cargo run -p ucellc -- check examples/hello/main.cer
    cargo run -p ucellc -- emit-llvm examples/hello/main.cer
    cargo run -p ucellc -- build examples/hello/main.cer
    cargo run -p ucellc -- run examples/hello/main.cer

当前按功能批次推进：动态 Vec、堆字符串及基础引用计数已写入源码；后续扩展 Owned 聚合字段、更多集合与标准库接口、精确活跃性析构、模块及 Actor/async 集成，再集中调试。正式 ARB/ABI、TLS、分布式运行时与性能工程仍待补齐，Linux 验收暂缓。参见 `工程记录/核心路线图.md`。

## 原生热升级 S0 原型

源码级的 Linux 与 Windows 脚本，尚未执行：

    bash scripts/native-spike-linux.sh
    ./scripts/native-spike-windows.ps1

该示例使用一个**故意不安全**的内嵌开发签名密钥。**绝不要**把它部署成生产签名方。

编译器部分 MIR 工具：

    cargo run -p ucellc -- emit-mir examples/hello/main.cer

精确的历史实现边界见 `工程记录/开发检查点.md`；当前状态以本页顶部与核心路线图最新检查点为准。CI 已在 push/PR 时自动运行。

## 原生 .cer Actor 引导（仅源码）

编译器现在包含一个受限的同步原生 Actor guest 后端。
它产出一个实现临时 GuestV1 C ABI 的 Rust cdylib 项目。
状态字段与 handler 需要显式的稳定 `@id` 标注。

    cargo run -p ucellc -- actor-check-upgrade examples/cer-player/v1.cer examples/cer-player/v2.cer Player 1 2
    cargo run -p ucellc -- actor-build examples/cer-player/v1.cer Player 1 target/cer-player-v1
    cargo run -p ucellc -- actor-build examples/cer-player/v2.cer Player 2 target/cer-player-v2

完整的升级演示包含单条活 TCP 连接、已签名实验性 ARB 包、
版本化操作系统动态加载与规范状态转换。预定的脚本：

    bash scripts/cer-native-spike-linux.sh
    ./scripts/cer-native-spike-windows.ps1

在本检查点**未执行**任何编译出的二进制或测试。生成代码、ABI 与 ARB 文件布局仍是临时性的。
参见 `docs/Actor兼容性.md`、`基础设施实现/网络通信/Actor通信-总览.md`、`docs/原生ABI-v1.md` 与 `基础设施实现/持久化归档/计数器日志.md`。

## 版本化消息与异步续延（实验性）

v0.1 源码现在包含：
- `ucell-wire`：有界、规范的版本化 Actor 消息帧；
  确定性 handler 目录与增量式 schema 适配器。
- `ucellc actor-build`：从 `.cer` Actor handler 声明生成 `message-catalog.bin`，
  与原生 guest、`initial-state.bin` 并列。
- `ucell-release`：在 prepare 期间从已验证 ARB 加载已签名目录条目，
  校验新旧消息并原子更新一个共享的版本目录。
- `ucell-app`：在与派发/迁移**相同的** Actor 锁下应用入站 wire 适配器，
  有界的请求 ID 去重在就地热升级之间保持有效。
- `ucellc-continuation` 与 `ucell-async-vm`：受限的顶层 await 状态机计划，
  以及一个使用 `ucell-coro::Frame` 与 CodeImage pin 的非阻塞、自有 Value 的源码级执行器。
- `ucellc-llvm`：真正生效的有限循环预算检查，而不是一条惰性的 safe point 注释。

仅源码的示例与预定命令：

    cargo run -p ucellc -- emit-async examples/continuations/async.cer
    cargo run -p async-frame-demo
    bash scripts/cer-native-spike-linux.sh
    ./scripts/cer-native-spike-windows.ps1

以上命令**尚未运行或验证**。该异步执行器**不是**原生 GuestV1 异步后端；
真正的无栈 Actor 调度、直接的 LLVM 异步下沉与受支持的 I/O 完成仍待完成。
源码级实现检查点见 `工程记录/开发检查点.md`。

## 新的原生异步里程碑（实验性）

代码库现在包含 `ucell-async-host`、`ucell-native-async` 与 `ucellc-native-async`。
运行时**同时**支持解释执行与可信原生异步 Guest 帧的有界 Actor 邮箱恢复。
独立的 GuestAsyncV1 扩展跨 DLL/SO 边界传递规范字节状态帧；
CodeImage 钉住保护被挂起的旧版本。

编译器现在能生成受限的原生异步 guest 项目：

    cargo run -p ucellc -- async-generate examples/continuations/native-source.cer Work 1 target/cer-async-work
    cargo run -p ucellc -- async-build examples/continuations/native-source.cer Work 1 target/cer-async-work

源码级原生端到端脚本（**未执行**）：

    bash scripts/cer-generated-async-linux.sh
    ./scripts/cer-generated-async-windows.ps1

此外还有一个手写的、可选的原生异步 ABI 示例：

    bash scripts/native-async-spike-linux.sh
    ./scripts/native-async-spike-windows.ps1

编译器产出的原生 crate 仍然是一个在受限 `ContinuationPlan` 之上的 AOT 打包解释器。
直接的 LLVM 异步生成、真实的操作系统 IOCP/epoll 集成与完整的异步 Actor 状态迁移
**尚未实现**。测试、编译与基准均推迟。

临时的 C/C++ 原生 guest 互操作接口在 `include/ucell_guest_abi.h`；
参见 `docs/原生ABI-C互操作.md`。该头文件**尚未**做过跨工具链的一致性测试。


## 直接异步原生编译器与持久化 Effect 日志（原型）

新的 `ucellc-async-mir` pass 产出类型化的、显式的帧/await 迁移。
直接原生标量后端生成编译后的 Rust 状态机 GuestAsyncV1 代码，
而不是更早的 AOT 打包解释器：

    cargo run -p ucellc -- emit-async-mir examples/continuations/native-source.cer
    cargo run -p ucellc -- async-direct-generate examples/continuations/native-source.cer Work 1 target/cer-direct-work

最终门示例脚本（未执行）：

    bash scripts/cer-direct-async-linux.sh
    ./scripts/cer-direct-async-windows.ps1

新的 `ucell-inbox` 提供持久化的每请求 `Prepared -> IntentLogged -> Committed` 记录。
Actor 异步 Host 的检查点屏障在**执行**外部副作用之前刷新等待帧与意图，
并在 Guest 恢复**之前**持久化响应。重启之后它重放已提交响应，
而不是重新派发副作用。没有响应的 `IntentLogged` 请求属于不确定状态，
**必须**在外部对账。

`ReleaseManager` 为源码续延与原生续延分别暴露了持久化"新建 spawn"与
"旧发布恢复"入口。持久化 Actor ID 必须稳定且带 fencing；
Runtime 本地的 ActorId 槽位**不是**持久化键。

重要：这**不是**全局精确一次，也**不能**防磁盘回滚，更不是一个完成的原生 LLVM 后端。
**未运行**任何中间构建/测试。


## 直接 LLVM 原生异步编译器（实验性）

类型化标量 `.cer` 异步编译器现在产出一个 LLVM 状态机执行核心，
外加一层 Rust C ABI 的 GuestAsyncV1 帧/编组 shim。
编译出的 Guest 在原生标量执行路径上**没有**解析器/解释器。

    cargo run -p ucellc -- emit-async-llvm examples/continuations/native-scalar-llvm.cer Work target/work.ll
    cargo run -p ucellc -- async-llvm-generate examples/continuations/native-source.cer Work 1 target/cer-llvm-work
    cargo run -p ucellc -- async-llvm-build examples/continuations/native-source.cer Work 1 target/cer-llvm-work

仅限最终门的示例脚本（**未执行**）：

    bash scripts/cer-llvm-async-linux.sh
    ./scripts/cer-llvm-async-windows.ps1

参见 `docs/LLVM异步原生访客.md`。这个受限后端仍缺完整的语言/ABI 一致性与生产性能验证。


## 有界外部副作用与 Actor 异步状态 fencing

新 crate `ucell-effects-executor` 提供一个固定 worker 池 + 有界工作队列。
可选的 `ucell-async-host` 与 `ReleaseManager` API 把阻塞回调卸载出去，
而不是在 M:N Actor 调度器 worker 上跑。已排队/正在运行的回调各自持有
自己的已签名 CodeImage 守卫，即便它们所属的 Actor 已被取消。

`ucell-app` 的 `StateTicket`/`CommitReceipt` API 支持乐观的异步 Actor 状态更新，
不会静默覆盖被并发消息或热迁移改过的状态。CAS 提交与正常 Guest handler 一样，
经由同一个 Actor 邮箱与状态锁串行化。新示例 `examples/async-ticket-demo`
演示了用新 ticket 完成"旧版本完成"与"成功"两条路径且不冲突：

    cargo run -p async-ticket-demo

这些示例与回归测试**尚未运行**。可靠的编译器所有权、原生资源/drop 生命周期验证
与生产级网络 I/O 仍需大量工程工作。


## 共享 Mio 原生钉住的多套接字 TCP 写（原型）

`ucell-net` 现在提供 `write_reactor`：一个就绪驱动的轮询线程服务多个套接字、
一个有界写队列、带代数标记的 `OpToken`、Callback/NativeIo 两类 CodeImage pin，
以及每连接字节公平预算。`WriteHandle.send_pinned` 返回 `WriteReceipt`；
`WriteHandle.send_to_actor` 把完成投递到类型化 Actor 邮箱，
**不需要**每个 I/O 一个线程。

`ucell-io` 使用不可变的稳定 `Arc` 字节缓冲区与 RAII `BufferLease` 检查计数：
过早的 `complete()` 会返回 `Busy`，而不是释放仍在一个同步非阻塞套接字调用里的字节。
源码 VM 现在使用确定性的、版本化 `ContinuationPlan` 指纹。

最终门命令（**未运行**）：
    cargo test -p ucell-io -p ucell-net
    cargo test -p ucellc-continuation -p ucell-async-vm

这还**不是**完整的 IOCP-overlapped 或生产级 TCP/TLS 驱动，
也不是"已测得高 QPS 吞吐"的证据。


## Actor 感知的 TCP 读 + Wire 入口（实验性源码）

`ucell-net/read_reactor` 是一个非阻塞 Mio TCP accept/read 驱动。
它把 Accepted/Data/Closed 事件投递进有界 Actor 邮箱。
可选的手动 credit 模式会在投递事件之后、读下一块之前
等待 `ReadHandle::resume(id)`。

`ucell-net/wire_frames` 从任意 TCP 分片/合并中重建带长度前缀的
`ucell-wire` 信封。当下游 Actor 邮箱满时，`WireIngress` 会限制已入队的
已解码消息数量并停止发放读 credit。版本化 Actor 适配器会保留被拒的
`WireEnvelope` 以便重试，并且只在 Actor 执行回合、持有迁移锁时做 schema 适配。

仅在最终验证阶段（**未运行**）：
    cargo test -p ucell-net -p ucell-app -p ucell-wire
新增源码测试包含一条连续 TCP 流，跨越一次活的 Actor v1→v2 升级，
并验证旧消息兼容性正确。

这不是带 TLS 认证、也没有基准数据的生产网络栈。


## Host 管理的 Actor Wire TCP 入口（源码原型）

新增的 `ucell-net::wire_service::ActorWireServer` 把真实的 Mio 套接字、
Actor 读 credit、有界增量式 Wire 解码、直接 `VersionedActorRef` 派发
与一个共享的条件重试 worker 拼在一起。监听器启动被门控，
直到路由状态发布完成。

`InboundLimits` 定义有限的已解码/未完成帧预算、最大连接数、命令数、
读块大小、重试间隔与远端明文策略。默认只允许 loopback 监听。
`IngressStats` 与 `RetryStats` 暴露资源上限与背压情况。

仅最终验收（**未执行**）：

    cargo test -p ucell-net -p ucell-app -p ucell-wire

相关笔记见 `基础设施实现/网络通信/宿主Actor通信服务端.md`、
`基础设施实现/网络通信/Actor通信-内存预算.md`、
`基础设施实现/网络通信/Actor通信-不完整预算.md` 与
`基础设施实现/平台IO/反应器停止准入栅栏.md`。


## 近期源码工作：连接生命周期、Actor 关停、LLVM 帧 v2

`ActorWireServer` 现在对部分 Wire 帧、以及接受对端之后的首个完整帧
都强制绝对截止时间。每 IP 连接限制与固定的 accept 尝试预算，
保护既有 Mio 套接字不被不公平的连接洪泛打垮。
Host 启动会等待内核监听注册的确认。

Actor 运行时现在支持显式地址关闭、在邮箱锁**之外**丢弃已排队的原生自有消息，
并且**永不**复用已溢出的 ActorId。原生 LLVM GuestAsyncV1 的帧指纹，
绑定到已签名 Actor 类型与 schema 身份；输出发布则拒绝重叠的 ABI 缓冲区。

仅源码的最终验收目标（**未执行**）：

    cargo test -p ucell-runtime -p ucell-net
    cargo test -p ucellc-async-mir -p ucellc-async-llvm
    cargo test -p ucellc-native-async

这些改动**不**意味着 Windows IOCP / Linux epoll / 分布式网络实现已经完成或有基准数据。


## 双向 Actor TCP Wire（仅源码原型）

`TcpReadReactor` 现在在其已接受套接字上支持全双工：有界非阻塞写与
credit 门控读在**同一个** Mio Poll 线程上并行运行，带 `SendReceipt` 完成
与有限的出站内存。

`ActorWireServer::bind_routed` 把 `RoutedWire` 交给一个业务 Actor。
Actor 可以调用 `request.reply(ReplyStatus::Ok, Value)`，在**同一个**套接字上
排入一条规范的、与请求关联的 `UCELRPLY` 响应。
独立的 `ReplyDecoder` 重建 TCP 回复帧，`WireCallBook` 提供有界的
客户端身份与截止时间匹配。

最终门命令，**未执行**：

    cargo test -p ucell-net
    cargo test -p ucell-app -p ucell-wire

源码：`crates/ucell-net/src/read_reactor.rs`、
`crates/ucell-net/src/wire_routed.rs`、
`crates/ucell-net/src/wire_replies.rs`、
`crates/ucell-net/src/wire_calls.rs`、
`基础设施实现/网络通信/通信-回复v1.md`。

这仍然是默认明文 loopback 的原型；原生 Windows IOCP、带认证的 TLS/QUIC、
完整的异步客户端传输、持久化投递与生产基准**都未**完成。


## Mio 出站 Actor Wire RPC 与升级安全回复（源码原型）

新增的 `ucell-net` `WireClient` 用**一个**操作系统 poll worker 驱动单条非阻塞
TCP 连接、有界 FIFO 发送与增量式回复解码。`ClientHandle.call` 返回与请求关联的
`CallReceipt`，不阻塞 Actor 线程；`ClientHandle.notify` 处理"发出即忘"的消息。
请求 ID、Actor 类型与 schema 都会被校验。

`ActorWireServer.bind_versioned_routed` 让可热升级 Actor 在其序列化状态回合之后
通过一个自有回调回复，同时服务端的 `WireReplyPort` 对每个请求只允许**一条**
已准入响应。服务端连接还支持有限的 FIN 排空与隔离的出站内存预算。

仅最终验证命令（**未执行**）：
    cargo test -p ucell-net -p ucell-app -p ucell-wire
    cargo test -p ucell-runtime

参见 `基础设施实现/网络通信/mio-异步RPC客户端.md`、
`基础设施实现/网络通信/版本化Actor-TCP回复桥.md`、
`基础设施实现/网络通信/通信-RPC运行中Actor升级.md`、
`基础设施实现/网络通信/tcp-FIN半关闭回复.md`。

还没有真正的 IOCP、TLS 认证或经过基准的吞吐。


## RPC 重放正确性与 Mio poll 公平性（未验证源码）

出站客户端现在生成操作系统随机的非零 64 位请求命名空间，
以及单调的 64 位每连接序列号。不同客户端不再会在可热升级 Actor 的
进程内重放缓存里可预测地碰撞。`ClientHandle.cancel` 可以丢弃
尚未开始写入的请求；已部分发送的帧一律写完，以保证后续 TCP 帧完整。

Mio 客户端与服务端在仍有命令/accept/套接字工作待处理时，
现在会用零超时的 `Poll` 刷新操作系统就绪状态，
而不是让虚拟积压无限期绕过 `Poll`。

仅最终验收用例（**未运行**）：
    cargo test -p ucell-net -p ucell-app -p ucell-wire

参见 `基础设施实现/网络通信/通信-RPC会话命名空间.md`、
`基础设施实现/网络通信/mio-RPC取消安全.md`、
`基础设施实现/网络通信/mio-poll公平性.md`、
`基础设施实现/网络通信/通信-RPC多客户端取消测试.md`。

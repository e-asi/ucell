# 原生 LLVM 异步 Actor——只读快照集成

开发分支：`feature/runtime-s0`。状态：**仅源码**，未执行任何编译、运行时测试、CI、sanitizer、原生卸载测试或基准。

## 已实现的"编译器 → 宿主"路径

```text
.cer 的 actor state / async on Handler
  |
  +-> 校验唯一的状态 ID、处理器 ID、标量字段/参数类型
  +-> 把每处 state.field 读取改写成不可变快照帧槽位
  +-> 显式拒绝状态变更或不受支持的裸字段访问
  +-> 类型化异步 MIR / 显式 await 转换
  +-> 原生 LLVM 标量状态机（machine.ll）
  +-> GuestAsyncV1 的 Rust 规范帧/效果/回复桥接
  |
  +-> actor-async-contract.bin（规范签名发布清单）
  |
  v
VersionedActorRef.snapshot_ticket()
  |
  v
ReleaseManager.spawn_native_actor_snapshot(...)
  |
  +-> 把 StateTicket.release_id 匹配到仍处于预备状态的 CodeImage
  +-> 匹配 Actor 类型 ID + 确切的 Schema 代
  +-> 针对该 CodeImage 保留 Continuation ImagePin
  +-> 解码清单并校验状态/处理器/参数字段
  +-> 构造规范的 GuestAsyncV1 START 帧
  +-> NativeMachine 校验原生库类型/schema 表
  +-> AsyncHost 的 Actor 邮箱轮次 / await 效果 / 回复关联
```

## 单 CodeImage 的 Hybrid Actor 剖面

`ucellc actor-hybrid-llvm-generate` 后端现在可以把一个或多个同步 LLVM 处理器，与 **1–64** 个不同的异步 LLVM 处理器，组合进同一个生成的 Rust cdylib。它发射两个原生 IR 文件（`actor.ll` 与 `machine.ll`），每个异步处理器各有独立的 machine 函数与规范续延 `FRAME_ID`，然后把两个编译产物与两个 ABI 桥接链接进**一个** CodeImage。

```shell
ucellc actor-hybrid-llvm-generate wallet.cer Wallet 1 OUT_DIR
ucellc actor-hybrid-llvm-build wallet.cer Wallet 1 OUT_DIR
```

只有同步的 Rust 桥接导出 `ucell_guest_v1`。异步桥接位于各自嵌套的 Rust 模块中，隐藏其重复的 ABI 入口点，只向父派发器暴露各自生成的 `FRAME_ID` 与 C ABI resume。恰好有**一个**公开的 `ucell_guest_async_v1` 导出负责选择正确的嵌套处理器。

签名 ARB 携带一个规范的 `metadata/actor-async-contract.bin` 资源，其中包含有界的、类型化处理器契约的 `AsyncActorDirectory`。START 帧多出一个 `Record[3]=U64(method_id)` 选择器。派发器按生成的处理器 ID 表校验它，剥离字段 3，然后把传统的 2 字段 START 帧转发给选中的桥接。

在 REPLY/TIMEOUT 时，续延保存的帧包含 `Record[5]=Bytes(FRAME_ID)`，由其原始 LLVM machine 生成。派发会比较确切的 32 字节指纹，并且**只**恢复那一个原生处理器，即使两个处理器共享同一个 await 序号。未知帧 ID 失败关闭；帧中不包含任何原生函数指针或状态引用。

签名 CodeImage 是共同的卸载/保留根。`ReleaseManager::spawn_actor_async_message` 接受一个 `VersionedActorRef` 与规范消息，通过 `StateTicket` 原子快照当前 Actor，然后选择匹配的签名目录条目与旧/当前预备 CodeImage，且不阻塞 Actor 调度 worker。

同步 `MessageCatalog` 目前只列出同步处理器。异步准入仍是独立的显式 API；普通的 `VersionedActorRef::send` 还**不会**透明地启动 AsyncSession。

## 快照语义

异步处理器**从启动那一刻读取状态**，而不是在每次恢复时读取活跃的可变 Actor 状态。这是一个有意的致性选择：其序列化续延帧中没有 `&mut ActorState`，也没有原生指针。每次 `state.field` 读取都映射到编译器预留的标量参数（i64/u64/bool）。所有快照参数都排在处理器消息参数之前。

宿主使用 `VersionedActorRef::snapshot_ticket()`，在其既有锁下原子地捕获 Actor 的原始状态与发布身份。票据包含发布 ID、Actor 类型 ID、Schema 版本、revision 与规范字节。

`AsyncActorSnapshotContract::make_start_frame` 在确切声明的 schema 下校验并物化状态，检查规范的 `message[0]=U64(handler_id)` 与所有编号参数，然后发射：

`Record { 1:U64(instance), 2:Array(snapshot_fields ++ message_args) }`

即使其他消息已经修改了该 Actor，或更新的默认发布已激活，续延仍可用这份旧的不可变快照完成。它**不能直接提交陈旧状态**；要引入改变状态的 await 语义，恢复后的轮次必须向 Actor 邮箱提交一份独立的 `StateTicket` 乐观提交，后者会拒绝任何变更过的 release/revision/状态字节。异步内部直接的 `state.field += value` 目前被拒绝。

## 签名 CodeImage 身份

生成的 Actor 异步项目有自己的 GuestAsyncV1 原生库与规范 `actor-async-contract.bin` 元数据。清单包含格式标签、完整的 u128 Actor 类型 ID、schema 版本、处理器 ID、限定名、**按声明顺序**的状态 ID/类型，以及**按声明顺序**的参数类型。

该清单是规范的有界 ucell-schema Value 二进制。编译器与宿主复用同一套编解码与严格校验库。必须保留 `Continuation` ImagePin，且 `NativeMachine::new` 会检查 GuestAsyncV1 的类型/schema 身份。

**签名发布集成现已存在：** 把 `actor-async-contract.bin` 作为资源类型 2、以 ARB 条目路径 `metadata/actor-async-contract.bin` 打包。`ReleaseManager::prepare` 先校验 Ed25519 签名 ARB，然后针对预备好的 Actor Schema 解码并校验该确切条目。若该元数据存在，prepare 还会在发布**之前**要求兼容的 `ucell_guest_async_v1` 原生导出。经过认证的清单字节保存在 Prepared 发布的元数据中。`ReleaseManager::spawn_native_actor_snapshot` 从该条目读取它们，而不是接受随意的旁挂文件。

更低层的 `ucell_async_host::spawn_native_actor_async_snapshot_pinned` 仍接受外部提供的字节，仅供受信任的宿主集成使用。直接使用它的调用方**必须**独立认证这些字节属于**同一个**签名发布；仅做字段/类型检查不是密码学认证。

签名 CodeImage 钉子会跨越挂起、恢复、超时、取消与最终续延析构而存活。

与新 Actor 不同，已存在的旧版本 Actor 在**全局**默认发布切换之后，仍绑定其旧的 `StateTicket.release_id`。只要那个旧 CodeImage 仍处于预备且被钉住状态，ReleaseManager 就允许其续延，但绝不会把旧快照悄悄映射进新的原生库。

## 命令行

```shell
ucellc actor-async-llvm-generate wallet.cer Wallet.Quote 1 OUT_DIR
ucellc actor-async-llvm-build    wallet.cer Wallet.Quote 1 OUT_DIR
```

生成 `src/lib.rs`、`machine.ll`、`Cargo.toml`、`build.rs`、`async-schema.txt` 与 `actor-async-contract.bin`。参见 `examples/cer-llvm-async-actor/`。

## 邮箱有序路由与 await 后的状态提交

宿主现在有一个选择性启用的签名路由门面 `ReleaseManager::route_actor_message`。它依据签名预备 CodeImage 的方法目录，在 `RoutedActorMessage::Synchronous` 与 `RoutedActorMessage::Asynchronous` 之间选择。两条路径都参与到 Actor 的有界邮箱中：

- 同步：`submit_release_bound` 在与派发相同的状态锁下检查确切的 CodeImage 发布，以 `GuestError::Version` 拒绝竞争迁移。
- 异步：`submit_snapshot` 在更早的同步消息之后入队一个票据捕获轮次。`PendingAsyncRoute::try_start` 轮询该回执而不阻塞 Actor worker，检查选中的原始发布，然后启动 GuestAsyncV1。
- 对于改变状态的异步操作，使用 `try_start_for_commit`（或 `spawn_actor_async_message_for_commit`）并轮询随之产生的 `AsyncCommitSession`。受信任的宿主 mapper 会把完成的规范结果转换为候选下一状态；Actor 邮箱 CAS 会比较捕获的 release/type/schema、状态 revision 与确切的先前快照。
- 邮箱满时，候选状态仍由协调器拥有，可以重试而**不**重新执行原生异步效果或 mapper。已提交的 revision 是终态，不会被重复入队。

原生续延的效果不会因取消或超时而回滚；精确一次的外部 I/O 仍取决于持久的效果身份与幂等性。普通的 `VersionedActorRef::send()` **未**被静默重定向到宿主路由器。参见 [异步Actor邮箱CAS](../runtime/异步Actor邮箱CAS.md)。

## 有意的限制

- 独立的原生 GuestAsyncV1 面向单个 `Actor.Handler`。Hybrid 把一个 CodeImage 内的同步 LLVM 处理器与 1–64 个异步处理器组合起来，具备签名目录与 `FRAME_ID` 路由；但普通 Actor 邮箱 send 到 AsyncSession 的集成、以及真正并发的有状态异步处理器提交，仍然**开放**。
- 快照字段与处理器参数都是标量 i64/u64/bool，最多 256 个字段与 64 个显式消息参数。
- 不支持异步状态写入、Actor 构造器参数、裸字段指针、任意 FFI 调用、聚合状态或存储的回调。
- await 通过既有的类型化续延 MIR 与 GuestAsyncV1 支持，受其当前直线/受支持分支的限制；任意嵌套的 await/循环尚未降级。
- 经过验证的 ARB 元数据抽取与 Hybrid 代码生成现已存在，但 CLI 仍只发射独立的契约/目录文件：把 `metadata/actor-async-contract.bin` 自动打进签名发布、多处理器 Hybrid 打包、直接的 Actor 邮箱启动路由、持久升级恢复、调度公平性、任意效果安全与原生卸载证明，仍不完整。
- 一旦统一的构建/ABI 验证阶段启动，某些未验证的编译器源码与回归测试可能仍需调整。

# 原生 LLVM 异步 Actor —— 状态快照契约

本示例演示编译器生成的 LLVM 续延状态机，配合 Actor 标量状态的
**只读快照**，并在同一个稳定 Actor 类型 ID 与 schema 版本下完成校验。

编译器现在有两种源码生成模式。对于独立的、纯 async 的 GuestAsyncV1 库：

```shell
cargo run -p ucellc -- actor-async-llvm-generate examples/cer-llvm-async-actor/main.cer Wallet.Quote 1 ./out/async-wallet
```

对于**推荐的受限混合模式** —— 用**一个**原生 CodeImage 承载
`Deposit`（同步 GuestV1）、`Quote` 与 `Audit`（两者都是异步 GuestAsyncV1），
放进同一个已签名原生库：

```shell
cargo run -p ucellc -- actor-hybrid-llvm-generate examples/cer-llvm-async-actor/main.cer Wallet 1 ./out/hybrid-wallet
```

两条命令都只生成源码；对应的 `-build` 命令会在之后一个显式的验证阶段
运行 Cargo 与 Clang。

生成的项目包含：

- `machine.ll`：编译后的原生标量续延
- `actor.ll`：原生同步 Handler 核心（仅混合模式）
- `src/lib.rs`：规范的 GuestAsyncV1 帧/效果/回复桥；
  混合模式还导出规范的同步 GuestV1 ABI，
  并为所有原生 async handler 提供单一派发器
- `build.rs`：把 LLVM 体链进 async guest cdylib
- `actor-async-contract.bin`：规范的已签名 Hybrid AsyncActorDirectory，
  同时包含 Quote 与 Audit 的 ID、字段快照、参数与 Schema 身份
- `async-schema.txt`：人类可读的帧与 handler 元数据

发布打包器会把生成的文件放到签名 ARB 资源路径
`metadata/actor-async-contract.bin`（kind 2）。
`ReleaseManager::prepare` 校验它的 Ed25519 签名与精确的 Actor Schema，
并拒绝一个缺少兼容 `ucell_guest_async_v1` 导出的库。
发布管理器自己保留那份已认证字节；它的高层 spawn API
**不允许**任何松散、由调用方提供的契约。

取得一个一致的 `VersionedActorRef::snapshot_ticket()`，
然后用 `VersionedActorRef`、规范 Actor 消息与实例 ID 调用
`ReleaseManager::spawn_actor_async_message`，
或用显式捕获的 ticket 调用 `spawn_native_actor_snapshot`。
已签名目录按消息 ID 选出 Handler，同一个已准备 CodeImage
在整个 await 期间保持钉住。这会校验原始旧发布身份，
并在**整个**续延期间钉住那个 CodeImage —— 即便一个全新的全局默认发布
已经被激活。

Actor 快照跨 await 是不可变的。如果 Actor 期间改了状态或升级，
这个异步操作可能用它那份旧快照跑完，但**不能**覆盖当前 Actor 状态。
未来任何异步状态写入都需要一次单独的邮箱提交，
使用原始的 `StateTicket`/revision fence。**没有任何**可变的直接状态指针
能跨越 await 存活。

这是**仅源码、未编译**的。混合模式把两个入口构建进同一个 CodeImage，
但现在支持 1–64 个 async Handler 共享**一个** GuestAsyncV1 导出，
resume 路由按 FRAME_ID 隔离。async 消息仍需要显式的 Host 侧准入
（不是普通的同步 wire 派发）。待办：带认证的多 Handler 热升级执行测试、
清单与签名包一起的原子打包、直接 Actor 邮箱集成、可靠的效果配额、
调度器公平性，以及端到端原生热升级测试。

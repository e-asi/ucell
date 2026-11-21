# 原生 Actor 的签名 ARB 打包

`actor-arb-sign` 将预编译原生库和编译器生成的元数据封装成签名 ARB。`sync`、`hybrid`、`async:HANDLER` 和 `stackless` 都支持跨状态版本的 `code_change`。ARB-v1 使用项目自有的二进制格式。

## 范围与发布不变量

一次签名发布必须把原生 DLL/SO、编译器产出的 Actor `MessageCatalog`、规范异步 Handler 目录，以及所有 await 之后的状态变更补丁，绑定到**同一个** Ed25519 根上。生成项目里躺 DLL 旁边的状态补丁**不**被宿主授权。`ReleaseManager::prepare` 在加载任何原生映像之前，**只**从经签名校验的 `.arb` 条目集中读取补丁。

打包逻辑由 `ucellc-packager` 的 `NativeActorArtifacts` 和 `ExpectedGeneratedMetadata` 提供。

收集器只纳入已知的、有界大小的常规文件；它会拒绝符号链接产物、超大的二进制/元数据、畸形的 actor 模块路径、不一致的 Actor schema、不兼容或重叠的同步/异步处理器 ID、非法补丁类型以及单补丁+多补丁冲突。它不递归爬取目录，也不对任意源码资产签名。CLI 打包期间会重新生成源码编译器剖面，因此生成元数据**必须**与当前 `.cer` 编译器的确切输出一致，而不只是 schema 版本相同。

## 签名条目布局

| 原始项目文件 | 签名 ARB 内的路径 |
|---|---|
| 编译后的原生 DLL/SO（显式提供） | `native/<basename>` |
| `message-catalog.bin` | `metadata/message-catalog.bin` |
| `initial-state.bin` | `metadata/initial-state.bin` |
| `actor-async-contract.bin` | `metadata/actor-async-contract.bin` |
| `actor-async-patch.bin`（单个异步处理器） | `metadata/actor-async-patch.bin` |
| `actor-async-patches.bin`（Hybrid 多处理器） | `metadata/actor-async-patches.bin` |
| Stackless 类型目录、目录哈希、帧布局 | `metadata/actor-type-directory.bin`、`metadata/actor-type-directory.sha256`、`metadata/native-frame-layout.txt` |
| 含 `code_change` 的 Stackless Actor 源码及文件名 | `metadata/stackless-source.cer`、`metadata/stackless-source-name.txt` |
| GuestV1 Actor 源码及文件名 | `metadata/guest-actor-source.cer`、`metadata/guest-actor-source-name.txt` |

单个异步补丁和 Hybrid 补丁目录互斥。Hybrid 补丁目录的每个 Handler ID 必须出现在签名的异步契约中。不修改状态的异步处理器无需补丁条目。

## CLI 集成

先生成并构建相应剖面的原生项目，再用能感知源码的命令签名：

```text
ucellc actor-arb-sign INPUT.cer ACTOR VERSION PROFILE \
  PROJECT_DIR NATIVE_FILE TARGET KEY_ID PRIVATE_KEY_FILE \
  COUNTER OUTPUT.arb

PROFILE = sync | hybrid | async:HANDLER | stackless
```

例如，对一个已存在生成源码、原生库与元数据的 Hybrid Actor：

```text
ucellc actor-arb-sign bank.cer Bank 2 hybrid \
  build/bank build/bank/target/release/libbank.so \
  x86_64-unknown-linux-gnu local /secure/ed25519.seed \
  17 build/bank-v2.arb
```

密钥文件恰好包含 32 个原始 Ed25519 种子字节。在 Unix 上不得对同组或其他用户可读；在 Windows 上应设置严格 ACL 并保护所在目录。生成的项目目录**不得**包含私钥。避免通过命令行参数传递原始密钥字节。该命令绝不覆盖已存在的 ARB 路径，并在写入新包后执行 `sync_all`（Unix 上还包括父目录同步）。

源码、处理器、状态版本、编译后的原生二进制、目标与签名密钥由操作者提供。命令会从 `INPUT.cer` 重新计算可信 Actor schema 与预期元数据，一次性收集确切的原生字节与配套元数据，逐字节校验所有元数据与源码重新生成的输出是否一致，对**内存中**的不可变 Bundle 签名，并通过 `ucell-arb::verify` 自校验。包中的 `release_counter` 必须为正，并作为单调回滚下限在外部管理。

**仍存在的重要安全缺口：** 原生二进制字节被签名了，但该命令无法独立证明任意提供的二进制确实由所给源码编译而来。要做到完全可复现/可信的发布流水线，原生编译、产物来源、编译器/工具链哈希、可信构建环境与签名，都应绑定在同一份来源证明之下。生成的 `.cer` 元数据一致性守卫**本身并不**证明原生二进制与源码的对应关系。操作系统装载器依赖与代码签名策略仍是独立要求。

## Stackless 状态迁移

在 Windows 上，先构建新版 DLL，再用同一份 `.cer` 文件签名。下面的 `Counter` 从 `count: u64` 迁移到 `balance: Option<u64>`。

```powershell
ucellc actor-stackless-llvm-build examples/vm-actor-bridge/program-code-change.cer Counter 2 build/counter-v2
ucellc actor-arb-sign examples/vm-actor-bridge/program-code-change.cer Counter 2 stackless build/counter-v2 build/counter-v2/actor-stackless.dll x86_64-pc-windows-msvc local $keyFile 2 build/counter-v2.arb
```

新版 Actor 在 `state { balance: Option<u64> = None() }` 后声明原有 Handler 和迁移回调。

```cer
code_change(1, old) ->
    if old.count >= 50 -> Err("count rejected");
       _ -> Ok(State { balance: Some(old.count) })
    end.
```

`actor-arb-sign` 把源码和文件名与 DLL、类型目录及原生帧布局一起签名。`prepare_signed_stackless` 先验签，再核对签名源码、目录、初始状态和每个 Handler 的原生帧布局，随后加载 DLL。回调使用签名包内的源码，`old` 的类型来自实例正在运行的状态定义。业务 Handler 仍以原生代码执行，迁移回调由宿主在燃料、时间和状态大小预算内执行纯计算。

宿主调用 `PausedCooperativeUpgradeBatch::acquire_preserving_mailboxes` 暂停整组实例并保留邮箱中尚未执行的请求。正在运行的 Handler 在旧代码上完成，到达 `all_quiescent()` 后，由 `PreparedStacklessRelease::upgrade_paused_group_all` 暂存每个实例的完整新状态。任一回调返回 `Err`、违反类型契约或耗尽预算，整组维持原状态和原 Handler。此时调用 `cancel()` 可恢复旧代码的消息处理。全部成功后调用 `resume_all()`，排队请求按原顺序使用新 Handler，已有 Actor 地址和回复接收端继续有效。

迁移要求既有 Handler 的编号、名称和签名兼容。没有对应回调时使用带默认值的兼容新增规则。

运行 `pwsh -NoProfile -File tests/integration/vm-native-upgrade-windows.ps1` 可验证实际 DLL 的签名装载、字段改名和改类型、双实例回滚后重试、原地址、排队请求与待读回复。门禁使用公开的开发测试密钥。

## GuestV1 状态迁移

三个 GuestV1 剖面使用同一套 `code_change` 语法。同步剖面可用 `actor-build` 或 `actor-llvm-build` 构建，混合和异步剖面分别用 `actor-hybrid-llvm-build` 和 `actor-async-llvm-build`。使用同一份源码和对应的 `sync`、`hybrid` 或 `async:HANDLER` 签名。异步单 Handler 构建命令用 `ACTOR.HANDLER` 指定入口，签名命令把 Actor 名和剖面分开传入。

下面的回调把 `count: u64` 迁移到 `enabled: bool`，并保留 `touched` 字段。状态字段和业务 Handler 继续使用所选 GuestV1 剖面支持的类型。

```cer
code_change(1, old) ->
    if old.count >= 50 -> Err("count rejected");
       _ -> Ok(State { enabled: old.count > 0, touched: old.touched })
    end.
```

`actor-arb-sign` 为这三个剖面同时签入 Actor 源码和文件名，源码上限为 64 KiB。旧版本的源码提供 `old` 的字段定义和既有 Handler 签名，包括异步 Handler 的回复类型。旧格式 ARB 可继续走原有的单实例迁移接口。若要进入这条整组迁移路径，请用原版源码和现有 DLL 重新签出当前版本的包，再以该包装载当前版本。

通过 `ReleaseManager::prepare` 验签并装载新版，再用 `activate` 设为默认发布。管理线程调用 `migrate_actor_group(&actors, release_id, timeout)` 更新现有实例。宿主让已经开始的 Handler 和异步状态提交完成，在边界冻结现有邮箱，验证全部回调和状态，再一次提交整组。如果某个实例拒绝、执行异常或超时，组内原状态和 Handler 继续运行。默认发布由 `activate` 单独管理。

排队请求保留顺序。通过 `bind_actor().send()` 接收的本地请求可跨兼容切换执行，已生成的回复可由原接收端读取。已开始的只读异步调用继续用原 DLL 和原快照完成。已经取到旧快照、尚未启动的本地有状态异步请求，在兼容切换后会重新排队取快照。网络请求和 `submit_release_bound` 仍校验指定发布的身份，旧版本 `StateTicket` 继续受版本检查约束。

`pwsh -NoProfile -File tests/integration/guest-native-code-change-windows.ps1` 为三个剖面构建真实 DLL 并签包，验证改名、改类型、双实例整体回滚和重试、邮箱顺序、未读回复，以及活跃异步提交导致的等待超时。

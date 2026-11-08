# 原生 Actor 的签名 ARB 打包——仅源码设计

状态：**未编译、未执行、未做生产验证**。分支：`feature/runtime-s0`。实验性的 ARB-v1 二进制信封仍是暂行格式，不是最终的规范 CBOR/RFC。

## 范围与发布不变量

一次签名发布必须把原生 DLL/SO、编译器产出的 Actor `MessageCatalog`、规范异步 Handler 目录，以及所有 await 之后的状态变更补丁，绑定到**同一个** Ed25519 根上。生成项目里躺 DLL 旁边的状态补丁**不**被宿主授权。`ReleaseManager::prepare` 在加载任何原生映像之前，**只**从经签名校验的 `.arb` 条目集中读取补丁。

新增 crate：`crates/ucellc-packager`（`NativeActorArtifacts`、`ExpectedGeneratedMetadata`）。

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

最后两条路径互斥。多处理器状态补丁目录只有在签名了多处理器异步契约时才是合法的，且每个被打补丁的 ID 都必须存在于同一目录中。不修改状态的异步处理器无需补丁条目。

## CLI 集成

先生成并构建相应剖面的原生项目，再用能感知源码的命令签名：

```text
ucellc actor-arb-sign INPUT.cer ACTOR VERSION PROFILE \
  PROJECT_DIR NATIVE_FILE TARGET KEY_ID PRIVATE_KEY_FILE \
  COUNTER OUTPUT.arb

PROFILE = sync | hybrid | async:HANDLER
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

## 仍待完成的验收

- 实际构建打包器、CLI 与运行时；在 Linux 与 Windows 上执行打包与签名往返/篡改测试。
- 在 schema、处理器与补丁校验之后，验证从签名包加载原生库，覆盖独立异步与 Hybrid 两种形态。
- 测试恶意符号链接与并发文件替换、Windows ACL/密钥管理、备份/还原、损坏的 ARB 以及单调发布计数器的拒绝行为。
- 证明真正的源码到二进制可复现性/可信构建来源、ABI 一致性与原生依赖信任。
- 证明在进程被杀、网络分区与真实外部效果下，Actor `StateTicket` CAS、迁移与持久收件箱的安全性。

本阶段只有源码与未执行的测试夹具；**切勿**把该签名命令当成生产发布流水线。

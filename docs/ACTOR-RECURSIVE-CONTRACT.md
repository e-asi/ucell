# ucell Actor 递归类型契约（SRC 阶段）

本模块负责将 `.cer Actor` 的递归类型声明接入现有的 `ucell-schema` 与 `ucell-wire`。
其目的不是直接把 `Option/Result` 原样放进未验证的 `Bytes` 字段，而是在所有入站、出站与状态版本边界保留**完整类型身份**。

## 编译器入口

```text
ucellc actor-type-contract examples/actor/recursive-contract.cer Inbox 1 ./out
```

生成四份文件：

| 文件 | 用途 |
|---|---|
| `initial-state.bin` | 规范化的初始 `ucell_schema::Value::Record` |
| `message-catalog.bin` | 版本化 `ucell_wire::MessageCatalog`，复用既有 Handler ID / 字段 ID |
| `actor-type-directory.bin` | 独立且完整的 state / Handler 参数 / 返回类型的递归描述符目录 |
| `actor-type-directory.sha256` | 目录原始字节的十六进制 SHA-256 校验摘要，**不是签名** |

本命令只生成并检查**类型契约元数据**，不会调用 `clang` / `cargo`、编译 Handler 代码，亦不把产物伪装成完整的 Guest ABI 或已签名 ARB。

导出时要求 `OUT_DIR` **尚不存在**：不覆盖旧版本的目录，避免不同版本的目录、Catalog 和状态文件混合。写入失败可能留下不完整的新目录；Host 必须校验全部文件、目录内容及可信发布摘要后才能装载。

## 编码与校验约定

- `i64/u64/bool` 沿用现有 `Value::I64/U64/Bool`，不会额外转换成 Bytes。
- `Option<T>`、`Result<T,E>` 和嵌套形式使用 `Value::Bytes` 作为 schema 载体，内部封装 `UCELSUM1` 8 字节魔数、2 字节 LE 类型描述符长度、2 字节 LE 载荷长度、UTF-8 完整类型描述符及 canonical inline LE 载荷。
- 载荷由 `ucellc_mir::sum_layout::ValueShape` 生成或验证。非法标签、非零闲置/填充字节、非规范 bool、错误类型、长度不匹配均拒绝，不因相同大小而混淆 `Option<u64>` 和 `Result<u64,bool>`。
- 每个 Typed Bytes 载体最多 8192 字节，嵌套布局本身沿用 `sum_layout` 的深度与大小上限；WireEnvelope 另受 `ucell-wire::MAX_FRAME` 限制。
- Wire 请求继续由 `UCELWIRE` 传递 Actor 身份、schema 版本、Handler ID 与 128 位 request ID；响应由 `UCELRESP` 携带关联 ID、成功值或不泄露内部异常的失败状态。
- 两者现有 SHA-256 都只是**非认证完整性校验**，不能替代 MAC、签名、连接授权或重放保护。

## Runtime API

`ucellc_actor::nested_contract::ActorTypeContract` 提供：

- `compile`：从完整解析/链接后的 Actor AST 构建确定性的状态 Schema、Catalog、类型目录及摘要。
- `encode_message` / `decode_message`：编码和校验带完整类型的消息参数，复用现有 UCELWIRE 格式；`wire_registry` 可供 Dispatcher 一次性安装 Handler Catalog。
- `encode_reply` / `decode_reply`：按 Handler 输出类型验证成功回复，失败回复不得包含业务载荷；校验 Actor/版本/Handler/请求 ID。
- `validate_state` / `read_state_field` / `apply_state_patch`：严格检查递归状态；补丁先验证每项更改，全部成功后才**返回新状态值**，不会修改输入引用。这是本地值事务，不涉及 Actor 邮箱锁、持久化或跨 Actor 提交。
- `require_additive` / `migrate_state` / `decode_previous`：增量兼容规则，不允许已有字段 ID、字段名、递归类型或 Handler 参数/返回值隐式变更。新状态字段使用显式默认值；不兼容变化必须进入未来的显式迁移机制。
- `verify_directory`：装载目录时同时比较规范字节、内部摘要和外部声明的可信摘要。外部摘要必须由 CodeImage 签名/Host 策略建立信任，不能只信任旁边的纯文本 SHA-256 文件。

目录中所有状态字段按 ID 排序，所有 Handler 按 ID 排序。对外导出的 Catalog 仍使用 `Kind::Bytes`，所以任何消费者都必须**同时加载并校验类型目录**，不能只根据 `Kind::Bytes` 进行升级判断。

## 仍未实现

- 递归 Actor Handler 本体的 LLVM 原生 ABI，`state.x` 在 Handler 内的读写与事务性提交，以及 GuestV1/Host 调度器的真实执行桥。
- Actor async/await 对嵌套值的快照和续体迁移。
- 与签名 ARB / CodeImage 装载器的目录强制绑定、原生调用版本 pin、分布式状态转换及外部副作用补偿。
- 不运行单元测试、编译或运行时验收时，不能宣称 Wire/Actor 端到端通过。

本阶段只进行了源码静态修改，并添加未执行的正反回归用例。状态为 **SRC**；后续仍要经过 BUILD / TEST / NATIVE / 并发及故障注入验收。

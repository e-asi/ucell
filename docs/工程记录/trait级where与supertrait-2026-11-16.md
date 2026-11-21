# trait 级 where 与 supertrait 开发记录

2026-11-16。继续 .cer 完整服务主线，保持 request/receive、普通 fn/on 与隐式挂起；无性能基准或全量测试。

## 本批实现

- TraitDecl 增加父约束和 where 谓词；`where Self:Parent` 与头部父约束归一，允许只包含前提的接口。
- 编译期继承图遍历、未知父接口/循环/深度检查；父 impl 独立选择，子接口完整检查父契约、继承关联等式与声明级 where。区分递归关联数据契约和无依据的循环 supertrait 前提。
- 父方法和关联类型查找保留原声明者。菱形共享成员去重，不同来源同名检查歧义，方法局部声明优先；不把父实现复制为子实现，不提供虚分派或自动父 impl。
- 泛型 blanket/名义实例、继承关联结果、默认方法与闭包、不同 impl 参数名的符号恢复贯通。多文件/Shell 链接保留新增元数据，子限定名可访问父方法。
- 新增五文件记录服务，`ServiceCodec` 通过菱形父接口组合 Decode/CodecInfo 与 trait where。泛型适配器和 Actor 只需单个子接口约束即可处理/保存 Record，含错误保留、Snapshot、Count 和 Clear。

## 定向验证

Cargo 命令均带 `--locked --offline`，库级只运行指定过滤的 `--lib -- --nocapture`。

| 检查 | 通过 |
| --- | --- |
| ucell-eval：_trait_ | 33（本批 super 8、where 8、associated 9、heap 8） |
| ucell-eval：closure_session | 7 |
| ucellc-parser：trait_tests | 6 |
| ucellc-mir：monomorphize | 29 |
| cargo check -p ucellc | 通过 |
| cargo build -p ucell -p ucellc | 通过 |
| node examples/select-service/super-trait-check.cjs | 14 个 CLI/AOT 场景 |

合计 **75 项不同库级定向检查**，其中本批新增 9 项。覆盖继承调用/关联投影、trait where、菱形去重、最近声明选择、泛型父实现/blanket/参数改名、默认闭包挂起、Shell 更新父实现后回调由 9 变 10、拒绝更强条件后仍为 10。负例包含循环继承、未知父接口、缺失父 impl、假等式、未满足的 where、无依据的循环父证明、同名歧义、关联重声明及没有子 impl 却调用子限定名。

CLI：默认/参数/空名称/超额 × 受管与原生共 8；常驻 × 两后端共 2，各 14 请求；Shell 执行/check-only 共 2，各 11 提交；同步 AOT 1；同字段不同名义类型的父等式启动前拒绝 1。原生服务 executions 为 85/85/80/73，常驻 258，均 fallback=false。错误 JSON/校验/超额保留原记录，Clear 后重新服务；Shell 在 reload 与删除原 codec/reader/saved 后，嵌套捕获仍返回相同 JSON。同步 AOT 菱形继承/默认方法断言通过、退出码 0。

已有 with_handshake_timeout 未使用警告与 LLVM target triple 提示保留，无新增编译警告。源码、CLI 日志、usage 和二进制指纹见[验证归档](trait级where与supertrait验证-2026-11-16/manifest.json)。

## 实现边界

继承关联名不允许在子接口重声明；不同父声明的歧义投影仍需后续完全限定语法。泛型继承 Self 投影需能由参数约束或结构匹配父实现确定，当前不提供通用延迟限定投影。dyn、trait 自身泛型、GAT、独立方法泛型/条件、独立版本 ABI、原生热更新/Shell 和集中平台验收未完成，完整 1.0 未完成。Heap 表示和复制规则不变。

[语义与用法](../language/trait级where与supertrait.md)、[服务入口](../../examples/select-service/inherited_record_service.cer)、[有限检查脚本](../../examples/select-service/super-trait-check.cjs)。

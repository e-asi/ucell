# 签名 ARB 的暂行剖面

当前的 ARB 编解码器是一个刻意受限的实验性二进制剖面，**不是** v2.2 方案里最终的规范 CBOR 互操作标准。

- 固定 magic `ARBBNDL1`；格式主版本=1、ABI 主版本、清单长度、条目数、单调发布计数器、目标长度、密钥 ID 长度、SHA256 内容根与 Ed25519 签名。
- 确定性的排序路径索引，每个条目包含类型、大小、存储 SHA256 与逻辑 SHA256。不支持压缩。
- 签名做了域分隔，认证内容根、目标、ABI、签名者密钥 ID 与发布计数器。载荷哈希覆盖所有内容字节。
- 上限：清单 1 MiB、4096 个条目、单条目 128 MiB、总计 512 MiB。
- 包检视必须使用调用方钉住的公钥完成校验；ARB crate 与离线 CLI 从不加载不受信任的代码。
- 拒绝大小写折叠路径冲突、绝对路径与穿越路径、未知段类型、未记账的尾部字节以及未知的强制版本。

待办事项：规范 CBOR 字节剖面与黄金向量、流式校验器、签名者吊销与外部信任策略、安全的不可变解包/缓存、系统 DLL 依赖闭包、TOCTOU 防御以及正式规范冻结。

CLI 预期用法（密钥材料必须在仓库之外管理）：

    cargo run -p ucell -- bundle sign ./package x86_64-unknown-linux-gnu private.key release-dev 1 game.arb
    cargo run -p ucell -- bundle verify game.arb release-dev public.key 1

在当前阶段未执行任何中间构建/测试。

# 三节点协调热更新功能示例

在仓库根目录执行：

```powershell
cargo run -p ucell-eval --example coordinated_release --locked --offline
```

源码：[coordinated_release.rs](../../src/ucell-eval/examples/coordinated_release.rs)。这是有限的功能执行，不是性能基准。

示例在当前进程内创建三个真实 TCP 回环端点：alpha 协调者，beta 的两台 VM，gamma 的一台 VM。Cookie 与签名密钥仅为示例内存中的固定测试数据。所有候选先通过同一 Ed25519 签名包验证，未授予管理权限的发布请求先被拒绝。

旧 Manager 请求等待计时器后才创建并调用 Counter。发布期间拒绝新的外部请求，保留旧请求 5、10、15；beta 先排空时，还会通过 TCP 接收一个后续 Add(2)，得到旧实现的 7。gamma 的旧回合仍在等待时，beta 不会提前冻结。全组排空后才准备、提交和放行，新 Add(1) 分别得到 108、111、116。

成功输出：

```json
{"participants":2,"vms":3,"oldTurnsPreserved":true,"causalReply":7,"newReplies":[108,111,116],"externalAdmissionFenced":true,"released":true}
```

`PublicationCohort`、`ReleaseAgent` 和 `Coordinator` 是宿主 API；本示例没有增加 CLI 批次发布命令，也不等同于多进程、跨机器或 Linux 验收。宿主须保持轮询、分派后续工作并保留 Prepared/InDoubt Agent；发布权限独立于 Cookie 节点连通权限。

[阶段、失败语义与接入边界](../../docs/architecture/release/跨VM与节点协调热更新.md)、[本批开发记录](../../docs/工程记录/跨VM与节点协调热更新-2026-11-15.md)。

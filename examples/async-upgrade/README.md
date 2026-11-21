# 新类型状态与在途 async 回合的热更新

这是可信 Rust 宿主的功能示例，使用实际 M:N 调度器与外部等待票据；不是签名发布 CLI。v1.cer 和 v2.cer 是同一 Actor 的两个版本。宿主以 `hold` 为外部等待点，在旧回合等待时排队一个升级和下一条消息。

```powershell
cargo run -p ucell-eval --example async_live_upgrade --locked --offline
```

预期结果：

```json
{"oldReply":5,"newReply":112,"version":2,"preservedOwnedState":true,"oldImageRetired":true,"addedDefault":true}
```

旧回合继续用 v1 完成并提交 5；回合结束后迁移状态，再用 v2 执行已排队的 Add(7)，结果为 5+7+100=112。已有 String、Vec、Map、Binary 和用户结构体的值保持，即使新源码改了它们的初始默认值；只有新增字段采用新默认值。旧等待票据不能恢复新帧。

`Actor` / `ScheduledActor` 提供 `request_upgrade(plan,image)`、`cancel_upgrade(receipt)`，回执 `status()` 为 Pending、Applied（含 revision）或 Failed。最多保留一个候选；丢弃回执不取消已受理升级。空闲时立即应用，执行中等待回合边界；ScheduledActor 即使没有下一条消息，也会在完成或取消当前回合后处理候选。手动驱动 Actor 在完成后下一次 poll 应用候选。`upgrade_when_idle` 仍可用于已空闲的 Actor。

本例的 Plan 与 CodeImage 真实性和匹配关系由调用宿主校验。运行时还检查版本递增、发布身份、Schema、Actor 类型与既有字段/消息签名兼容性，状态迁移失败不会部分切换。后续已接[签名发布入口](../signed-hot-update/README.md)和[同 Service/单入口池整组更新](../group-hot-update/README.md)；不兼容类型变更、跨 VM/分布式协调及跨版本挂起 PC 迁移仍待开发。物理 I/O 持有的旧代码引用继续遵循原取消/完成生命周期，不能根据升级成功就强行卸载。详见[热更新设计](../../docs/architecture/release/OwnedActor回合边界热更新.md)。

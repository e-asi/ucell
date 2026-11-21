# 多 Actor 与实例池热发布

Manager 保存 Counter 的本地引用，Add 首次调用创建 Counter，后续调用复用其状态。新包修改 Counter 的 Add 为 value+100，增加一个默认字段；Manager 与已创建 Counter 一起升级，引用和已有状态保持。

生成只供本例使用的公开固定测试密钥签名包，输出目录内已有文件不会被覆盖：

```powershell
cargo run -p ucell-eval --example group_publication_fixture -- target/group-update-demo
Get-Content examples/group-hot-update/session.txt -Raw | target/debug/ucell.exe serve examples/group-hot-update/v1.cer --actor Manager --upgrade-bundle target/group-update-demo/manager-7.arb --upgrade-trust fixture-only=target/group-update-demo/fixture.pub --upgrade-entry manager
```

预期 Add(5) 返回 5；publication 成功，actors 为 2、Schema 为 2；Add(7) 和 Total() 均为 112。生产发布请使用部署者自己的离线密钥及既有 bundle sign 命令，不使用此测试密钥。

`resident::Pool` 通过 prepare_signed_publication + publish_signed/publish_exports 更新所有活实例和嵌套本地 Actor，并替换未来 spawn 使用的目录。运行场景中两个 Manager 与两个 Counter 同时升级（actors=4）；旧实例分别继续累计，新实例首次 Add(2) 返回 102。

对已安装 factory 入口，新增 `--upgrade-spawn`，升级目标取 `--upgrade-entry`：

```powershell
target/debug/ucell.exe serve-node examples/group-hot-update/factory.cer --actor Factory --export factory --export-handler Health --node beta@localhost --accept alpha@localhost --local-dev --spawn-bundle target/group-update-demo/manager-3.arb --spawn-trust fixture-only=target/group-update-demo/fixture.pub --spawn-allow manager --upgrade-bundle target/group-update-demo/manager-7.arb --upgrade-trust fixture-only=target/group-update-demo/fixture.pub --upgrade-entry manager --upgrade-spawn --check
```

`--check` 验证旧安装包及新候选，不启动节点/VM。运行服务时移除 --check，按现有发现服务/节点连接流程部署，服务在请求间隙检查文件变化。该命令只更新 manager 入口的实例池与未来创建模板，factory 基础根和其他安装入口保持原版本。

同一端点上池内实例的导出目录一起切换，地址、组成员与监视身份保持；必须提供所有实例和别名，遗漏时拒绝整个发布。旧目录/已排队旧请求被拒绝，新客户端用新契约和 Schema 版本重新查询。热发布不重新执行存量实例的 Init，新创建实例正常执行新版本初始化。

当前为单进程/单 Service 或单入口实例池的静止点更新；有在途回合、排队消息、启动/退避中的监督任务时拒绝。不同 VM/不同入口/跨节点的共同提交、自动引用刷新、跨版本挂起 PC 迁移和持久回滚仍待开发。详见[整组发布语义](../../docs/architecture/release/多Actor与实例池热发布.md)。

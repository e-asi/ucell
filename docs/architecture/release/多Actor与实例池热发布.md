# 多 Actor 与实例池热发布（2026-11-15）

本批扩展上一轮单 Actor 签名发布：一个 Service 内的所有活 Actor、监督重启模板、本地操作目录和实例池的未来创建模板可以在请求静止点共同更新。factory 可更新指定已安装入口的全部实例和对应远程目录，其他入口不参与。

## 本地组事务

`Service::upgrade_catalog_when_idle(expected,next)` 先验证原目录及所有原 Actor 类型/操作签名的兼容性。按 Owner 准入锁 → 各 Actor 执行锁 → 本地目录锁的顺序持锁，拒绝关闭、未就绪、等待/排队中的成员，以及初始化/退避/重启未稳定的监督任务。

先为每个成员计算完整新状态、revision 与 Plan/CodeImage，全部成功后才交换存储。正常返回的类型、迁移、身份、预算错误不会留下部分更新。新状态的编码总量最多 8 MiB，配合原成员数、字段、布局及单值预算。原状态与镜像引用在执行锁释放后退休。

同时替换本地 Actor 操作目录和监督子项的重启计划/镜像；后续 spawn 与手动/策略重启使用新版本，ActorRef、ChildRef、名称、监视和本地链接身份保持。已有值保留，新增字段填默认值，已有 Init 不重跑。旧镜像只有在宿主/等待/I/O 等所有引用释放后才能回收，本批已消除驱动永久固定初始 Catalog 的引用。

Session 的 publish_signed/publish_export 复用该组事务，原 :upgrade 入口现在可以更新包含本地 Actor 调用的服务。Pool 新增 prepare_signed_publication、publish_signed 和 publish_exports；全部根及其嵌套 Actor 更新完成后，后续创建使用新计划。空池也可替换创建模板。

## 实例池与远程目录

`Host::prepare_entry_publication` / `publish_entry` 选择一个已安装签名入口。沿用受信 key、counter、release、预算、权限及目录兼容检查；还要求公开 Handler 和初始化入口不变、容量上限不扩大，并拒绝降到当前实例数以下。候选绑定旧镜像，过时候选拒绝。

导出事务接受完整 owner 集合和更新列表。在同一端点导出锁内，校验所有旧 Binding、owner、版本与公开集合，要求这些 owner 的所有导出/别名都包含在列表中。完成组内状态/代码/模板安装后再一起更新目录。校验失败不会执行安装回调；存量地址、代际、组成员、owner 和唤醒上下文保持。

`Incoming::export_current()` 继续在业务分派前拒绝旧目录包；新查询/进程组返回新目录。客户端仍须按新契约重查，升级不自动重放消息或刷新已保存远程引用。

serve-node 新增 `--upgrade-spawn`，使用原 --upgrade-bundle/--upgrade-trust/--upgrade-entry 参数选择已安装入口实例池；未指定时仍更新基础根组。文件内容去重、失败回执和 --check 无 VM/网络语义保持。发布回执增加 actors 数量及 bindings 列表。

## 范围与验证

本页描述原即时静止点事务，覆盖单 Service 或一个已安装入口的实例池，繁忙组仍立即拒绝。后续已新增[跨 VM 与节点协调热更新](跨VM与节点协调热更新.md)：宿主可显式选择整组在途排队、多 VM 准备/提交/放行，以及预装签名候选的节点分阶段协调。当前是库级能力与真实 TCP 回环示例，尚未提供多节点 CLI 批次发布、持久协调决定或跨机器瞬时原子切换。完整自动回退、跨版本挂起位置迁移和跨重启持久防回滚仍待开发。

定向场景覆盖两个 Manager/两个 Counter 共四成员更新、更新后新建成员、远程两个实例同切换并保留独立状态、其他入口隔离、旧排队请求拒绝、漏报 owner 拒绝，以及繁忙组无部分更新、监督重启使用新代码和旧引用退休。相关 --upgrade-spawn CLI 静态检查通过，未做多进程服务/跨机/Linux 验收，未跑性能基准或全量测试。

[示例与命令](../../../examples/group-hot-update/README.md)、[签名包格式及基础入口](签名热发布与远程目录切换.md)。

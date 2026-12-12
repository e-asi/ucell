# Web Observer 验收台

从仓库根目录启动。脚本会构建 `cel`、打包样例、启动本机 Observer，并进入 `observer>` 验收终端。用浏览器打开脚本打印的完整地址。命令和网页观察的是同一个 VM。输入 `quit` 或关闭终端输入可退出。

```powershell
node examples/observer-lab/launch.mjs
```

需要 Node.js 22 或更新版本。使用已有的二进制时传入 `--cel target/debug/cel.exe`，Linux 上去掉 `.exe`。业务 TCP、WebSocket 监听器和 Observer 都使用回环地址及临时端口。

## 默认数据

| 页签 | 可以验收的内容 |
| --- | --- |
| System、Load Charts、Memory Allocators | VM 资源数量、调度数据、内存分项。后台每约 900 毫秒处理 Actor 消息并向本机 TCP 连接写入数据。 |
| Applications | 应用 `observer_lab` 的模块、注册名、监督关系和多层监督树。三个监督根为 `obs.jobs`、`obs.cache`、`obs.api`。 |
| Processes | 64 个空闲 Actor 和多名注册 Worker，足以翻页。搜索 `obs.jobs.worker.0` 查看状态字段、进程字典和 Links / Monitors。 |
| Ports、Sockets | 应用的 WebSocket 监听器、TCP 监听器、8 对空闲连接及 1 对流量连接。流量连接的读取端在等待时显示挂起。 |
| Table Viewer | 57 张表，包含普通、Ordered Set、Bag 和 Duplicate Bag。搜索 `obs_sessions` 可翻 192 行，查看文本与 Hex 预览。私有表 `obs_private` 可验证浏览权限。 |
| Trace Overview | 实际的 Actor 创建、消息投递、接收、处理和退出事件，可按 Actor ID 与事件过滤。 |
| Cel Shell | 在当前浏览器连接中定义并调用 Cel 函数。依次载入并执行“定义函数”“绑定闭包”“调用两者”，最后一次返回 `42`。 |

点击 Actor ID 或「详情」会打开独立窗口，可把不同 Actor 拖到不同屏幕同时查看。再次点击同一个 Actor 会聚焦已有窗口。每个窗口可以单独调整采样间隔或暂停。

要观察调用栈，可以先打开 `obs.jobs.worker.0` 的「详情 → 调用栈」，再在验收终端输入 `queue 8000 15`。在这 8 秒里点击「刷新」，当前帧会显示 `SampleWorker::Hold` 正在等待 `std::time::sleep_ms`。处理完排队消息后，Actor 回到空闲状态，实时栈也会清空。

在 Load Charts 中，「总利用率」按全部调度线程的 CPU 时间和采样间隔计算。点击图例中的线程编号可查看该线程的独立曲线，再点一次可收起。调度总览和单线程图的纵轴各自按最近 60 秒的峰值调整，最高为 100%。

## 终端命令

| 命令 | 操作 |
| --- | --- |
| `status` | 打印样例 Worker ID 和当前规模。 |
| `queue 10000 120` | 让 `obs.jobs.worker.0` 挂起 10 秒，同时排入 120 条普通消息。立即打开该 Actor 的「消息」和「调用栈」页。 |
| `burst 100` | 向 `obs.cache.worker.0` 投递 100 条消息，并打印用于筛选的 Actor ID。 |
| `crash` | 让 `obs.api.worker.0` 的处理函数失败，由监督者重启并打印新旧 ID。可同时观察重启次数和退出事件。 |
| `pulse` / `load off` / `load on` | 发一条 TCP 数据，或启停默认后台流量。 |
| `actors N` / `rows N` / `sockets N` | 调整空闲 Actor、`obs_sessions` 行数、空闲 TCP 对数。 |
| `stress` / `reset` | 切换至 2,000 个空闲 Actor、100,000 行、64 对 TCP，或恢复默认规模。 |
| `max` | 切换至 10,000 个空闲 Actor、1,000,000 行、256 对 TCP。 |
| `url` / `help` / `quit` | 显示地址、查看命令或退出。 |

验证追踪时，先在 **Trace Overview** 点「开始追踪」，再执行 `burst 100` 或 `crash`。输入终端打印的 Actor ID。消息处理可筛选 `complete`，监督重启可用旧 Actor ID 筛选 `exit`。要验证网页中的「停止 Actor」，可选择 `obs.api.worker.1`，再通过注册名查找重启后的实例。

Bag 查询可以打开 `obs_tags` 后输入 UTF-8 键 `topic`。Duplicate Bag 使用 `obs_events` 和键 `click`，便于检查相同值的多次出现。

## 压力档和自动检查

```powershell
node examples/observer-lab/launch.mjs --stress
node examples/observer-lab/smoke.mjs target/debug/cel.exe --stress
```

两个脚本也支持 `--max`。高档位可用于观察分页、采样和资源变化。自动检查通过 Observer 的真实 WebSocket 验证数据，并执行挂起邮箱、事件筛选、监督重启、扩容和退出。省略压力参数可只验收默认场景。

向 `smoke.mjs` 传入 `--idle` 可额外验证暂停流量、终端空闲 35 秒后，仍能在同一 VM 中使用命令和 Observer。

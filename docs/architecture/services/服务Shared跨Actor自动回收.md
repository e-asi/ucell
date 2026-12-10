# 服务 Shared 跨 Actor 自动回收

> 本文归档的是已停用的通用可变 `Shared<T>` 实现。现在的跨 Actor 表示例使用 `std::table` 的继承者机制。运行命令见下方的[当前示例](#当前示例)。

2026-11-16。普通 run/eval、run-project 和本地常驻 serve 已接通 Shared 自动回收；受管与 LLVM native-segments 使用同一个宿主资源管理器。源码继续普通 fn/on、request/receive 和隐式挂起。

## 使用语义

Shared 句柄可以交给其他 Actor、放入状态、闭包、集合或另一个 cell。创建者退出后，只要其他位置仍持有它，cell 就继续存活。最后一个可达根释放后，运行时在安全点清理 cell 并归还 Actor 容量。

```cer
actor Holder{
    state{cell:Option<Shared<u64>>=None;}
    Put(cell:Shared<u64>){state.cell=Some(cell);}
    Clear(){state.cell=None;}
    Read()->Result<u64,String>{
        case state.cell of
            Some(cell) -> shared_get(cell);
            None -> Err("empty")
        end
    }
}
```

两个 Holder 保留同一 cell 时，清空其中一个不会影响另一个；清空或停止最后一个持有者后回收。闭包捕获和容器元素按同样规则追踪。`shared_close` 继续提供主动关闭：立即使所有别名失效，确定的资源释放可以继续用它。

Shared 写入仍在 cell 回合独立提交；调用方后续失败不撤销已完成写入。失败、业务 Err、取消或超时结束回合后，未逃逸的新 cell 自动清理，其他 Actor 状态保留的别名继续有效。整个运行域退出统一关闭所有 cell。

## 回收根与消息交接

| 位置 | 保留规则 |
| --- | --- |
| Actor 已提交状态 | 追踪实际 enum/Fn 载荷及容器中的 Shared 与 Ref |
| 排队消息参数 | 准入时登记保留；消费、取消或丢弃队列时释放 |
| 监督启动/重启参数 | 监督条目保留期间继续追踪；移除条目或父进程退出后释放 |
| 执行中的局部值 | 追踪 SSA 寄存器、普通 helper 栈、异步父帧和挂起 carry |
| 外部操作的参数/结果 | 在执行帧与控制线程交接期间持有临时保留；恢复到类型化帧后移交 |
| request/post 的排队回复 | 跟随对应 Ref 的可达性保留，receive/cancel/丢弃最后 Ref 后清理 |
| Rust 宿主回复 | Call/ReplyReceiver 持有回复保留；宿主长期保留解码值时使用 Lease |

追踪运行域与名义类型，普通整数不作为能力。Shared 内容与 Ref 回复作为同一张图遍历；没有外部根的 cell → Ref → 回复 → cell 循环也会回收。仍存活的 Ref 保留回复顺序和迟到回复，receive 超时规则保持。已准入请求继续按原协议执行；丢弃不可再接收的回复不会回滚其已提交副作用。

存活 Actor 的状态和监督重启模板本身是根，外部不再持有它们的 ActorRef/ChildRef 不等于进程或监督条目退出。清空状态、停止持有者、unsupervise 或父进程退出，才相应释放这些根。

回收由本地控制线程执行，使用准入封口、实例注册锁和 Actor 执行锁建立一致快照。通常避开正在执行的片，连续争用时等待有限执行片边界，保证收集可推进；不等待全组的计时器或 I/O 结束。已有发布封口期间暂停回收，目录切换前启用新 Shared 类型的保留记录。

收集期间持有本运行域中各 Actor 的执行锁，同组内未使用 Shared 的 Actor 也可能延后执行。控制线程负责本地准入、消息分派和回复交付，扫描也会占用这条路径。收集的停顿范围与复制成本见 [Actor 数据所有权、复制与回收](../../language/Actor数据所有权与回收.md#shared-gc-会停住哪些-actor)。

回收是安全点上的异步清理，SSA 槽中的保守引用可延迟到覆盖或分段清理时释放。长期 accept/服务循环不会因为“回合尚未返回”而保留所有曾创建的 cell。逻辑预算与 Actor 容量保持；回收不等于操作系统 RSS 立即下降。

## Rust 嵌入边界

使用 `ScheduledActor::try_call` 后，在 Call 存活期间读取 `receiver()`，Shared 回复受到保护。`into_receiver()` 返回保留资源的 `ReplyReceiver`，提供 recv/recv_timeout/try_recv 和借用迭代。

若解码值要超过 Call/receiver 生命周期，调用 Call 或 ReplyReceiver 的 `retain_shared_reply()` 并保留返回的 Lease；释放最后 Lease 后允许回收。宿主重新投递能力时，在新调用准入完成前保留旧 Lease。JSON 显示结果不构成可重新导入的运行时能力。

`Service::shared_stats()` 和 `resident::Session::shared_stats()` 提供缓存的 live/created/collected/root_leases/passes，供宿主排查和定向验证；不增加业务管理命令。

## 当前示例

```powershell
target/debug/cel.exe serve examples/select-service/shared_auto.cer --actor Root
node examples/select-service/shared-auto-check.cjs
```

创建者指定第二个 Holder 为表的继承者。创建者退出时表转交给继承者，清除第一个 Holder 的句柄后仍可从第二个读到 `7`，继承者停止后表句柄失效。脚本向受管与 LLVM 原生服务各发十个请求，检查失败后仍能服务，并在一次请求里依次停止 140 个临时计数器的所有者，确认各自的句柄失效。[表继承示例](../../../examples/select-service/shared_auto.cer) · [验收脚本](../../../examples/select-service/shared-auto-check.cjs)

## 历史实现的范围

旧实现的自动清理范围为本地带 Catalog 的服务运行域。Shell 单独管理会话中的根，泛型载荷在具体化后使用同一套根图和清理规则。[泛型载荷的历史设计](../../language/泛型Shared载荷.md) · [Shell 后端的历史设计](../runtime/ShellShared后端与资源清理.md)

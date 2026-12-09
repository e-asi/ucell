> 历史设计记录，包含早期 Shared 与 GC 方案。当前使用方式见[Actor 数据与所有权](../language/Actor数据所有权与回收.md)。

# Actor 数据所有权、复制与回收

每个 Actor 实例拥有自己的 `state`、输入邮箱和当前 Handler 的执行帧。两个实例即使来自同一个 Actor 类型，也各自提交状态。`ActorRef<T>` 让调用方给目标实例发消息。`Shared<T>` 则让同一运行域内多个 Actor 访问同一个可变 cell，访问通过 cell 的操作串行处理。

例如 `Shared<u64>` 指向一个共享计数值。两个 Actor 拿到同一份句柄后，一个调用 `shared_add`，另一个在更新完成后调用 `shared_get` 就能读到新值。[共享句柄的最小示例](../language/匿名函数与共享可变捕获.md#sharedt)

## 数据归谁

| 数据 | 持有范围与可见性 |
| --- | --- |
| `state` 字段 | 属于声明它的 Actor 实例。一次 Handler 在私有候选状态上运行，正常结束后提交。运行时错误、取消等失败会放弃候选状态。业务返回 `Err` 仍属于正常结束。 |
| 局部变量、消息参数和普通返回值 | 都是当前调用持有的值。挂起保留当前帧所需的值，恢复后继续使用。接收方修改普通集合或字符串，发送方手中保留的值不受影响。 |
| `String`、`Binary`、`Vec`、`Map`、`Heap<T>`、`Owned<T>` | 遵循值与所有权规则。运行时可以复用或共享内部存储，源码观察到的仍是各自的值。 |
| `Shared<T>` | 句柄可复制、传消息或存到状态中。所有别名都指向同一个 cell。创建者退出后，其他持有者可以继续访问。`shared_close` 使该 cell 的所有别名失效。 |
| `ActorRef<T>`、`Ref` | 复制句柄会保留同一个目标或请求标识。Actor 的状态留在目标实例。`Ref` 回复按接收方邮箱及其类型规则交付。 |
| 闭包、结构体、枚举与集合 | 包装方式不会改变载荷的语义。捕获普通拥有型值会移动它，显式 `clone` 可保留原值。捕获或复制里面的 `Shared<T>` 仍访问同一个 cell。 |
| 套接字句柄 | 数值句柄指向 VM 托管的连接。复制数字仍指向同一连接。TCP 的关闭回收责任、主动收包以及被动 Packet4 批量非阻塞直通快路径均由控制 Actor 管理，`controlling_process` 用于移交控制权。 |

查看[闭包和 Shared 操作](../language/匿名函数与共享可变捕获.md)、[Ref 规则](../language/Ref与选择性接收.md)及 [TCP 控制权](../architecture/services/启动参数连接控制权与优雅停机.md)。

## 什么时候会复制

| 操作 | 源码语义与实现成本 |
| --- | --- |
| 赋值、传参和返回 | 整数、布尔等 Copy 值按值复制。消费拥有型值的操作移动所有权，原绑定要重新赋值后才能再用。执行器在能证明独占时可复用集合缓冲区，具体分配与复制取决于操作和后端。 |
| `clone(value)` | 保留可独立使用的值。动态字符串、Binary 和集合常常需要复制缓冲区。部分原生路径会先增加引用计数，在需要独占更新时复制。`Heap<T>` 或 `Owned<T>` 的本地快照也可保留底层节点。包含 `Shared<T>` 的值只复制其中的句柄，cell 内容仍共享。 |
| `&value` | 在支持只读借用的接口中访问现有值。借用受生命周期检查约束，不可传进跨 Actor 消息或跨挂起继续使用。 |
| 本地 `send`、`call`、`request` | 按参数类型应用 Copy 或 move。当前调度器把参数值移动进目标邮箱，准入时会做类型化编码校验，创建 Handler 执行帧时会克隆参数值。回复经过类型化编码与解码。因此即使调用方移动了大集合，本地消息也有与载荷大小相关的成本。 |
| 跨节点消息 | 支持的载荷按逻辑值编解码并经网络发送。带 `Shared<T>` 等本地运行时能力的远程参数或回复会被拒绝。 |
| Actor 的状态提交和读取 | 当前受管调度器在 Handler 开始时从已提交状态解码出本回合使用的值，结束时编码候选状态与业务回复。大型状态也会产生边界开销，即使某个 Handler 只读取少量字段。 |
| `Shared<T>` 的读取和更新 | `shared_get` 返回普通载荷的独立快照。`shared_set` 按值接收替换内容，`shared_swap` 替换内容并返回旧值快照。修改取出的 `Vec` 或 `String` 后，需要写回才会更新 cell。若载荷包含另一个 `Shared<U>`，快照中的嵌套句柄仍指向原 cell。 |
| `Heap<T>`、`Owned<T>` 经过可移植编码边界 | 编码器按逻辑值展开本地表示，解码器重建接收端的值或句柄。这个过程可发生在状态提交、类型化回复、远程消息和检查点。 |

`shared_add` 对 `i64/u64` 在单次 cell 操作里完成读取、溢出检查和更新。分开调用 `shared_get` 与 `shared_set` 会经过两个回合，其他 Actor 可以在中间更新同一个 cell。cell 写入与调用方 Actor 的状态分别提交。

```cer
actor Reader {
    on Size(data: Binary) -> u64 { return len(data); }
    on Add(counter: Shared<u64>) -> Result<u64, String> {
        return shared_add(counter, 1);
    }
}

fn main() -> Result<u64, String> {
    reader = spawn(Reader);
    data = <<1, 2, 3>>;
    size = call(reader, Reader::Size(clone(data)));
    counter: Shared<u64> = shared_new(0)?;
    call(reader, Reader::Add(counter))?;
    assert(size == len(data));
    stop(reader, Reader);
    return shared_get(counter);
}
```

这个程序返回 `Ok(1)`。复制 `data` 让调用方可以继续用原 Binary。传给 `Add` 的则是指向同一个计数 cell 的句柄。

实现入口见[邮箱准入与建帧](../../src/cel-nested-vm/src/async_actor.rs#L189)、[类型化编解码](../../src/celc-actor/src/nested_contract.rs#L59)和[拥有型值的边界编码](../../src/celc-mir/src/owned_boundary.rs)。

## Shared GC 会停住哪些 Actor

`Shared<T>` 在本地服务运行域里使用**按可达性标记和清理**。控制线程从 Actor 状态、执行帧、排队消息和宿主保留记录收集根，再沿着 cell 内容及可达 `Ref` 的回复继续遍历。标记完成后关闭无根可达的 cell，并清理不再可达的受跟踪回复。互相引用的一组 cell 只要整体失去外部根，也可以回收。普通数据只在可能包含这些句柄的路径上被检查。普通堆值的释放走所有权、引用计数或执行上下文的生命周期。

**一次扫描能让同一运行域的 Actor 组停顿。** 收集器持有该组的准入锁与实例注册锁，并取得组内各 Actor 的执行锁，在锁内遍历根和清理 cell。因此同组中从未使用 `Shared<T>` 的 Actor 也可能延后执行，组内消息分派和回复交付也可能变慢。独立运行域和 I/O 驱动继续各自运行，等待这些 I/O 结果的业务 Handler 仍可能延后恢复。

包含 Shared cell 类型的本地服务会启用收集。启用后，本地控制循环在处理命令或等待到期后尝试扫描。通常遇到正在执行的 Actor 就跳过本轮。连续因执行锁争用推迟 8 次后，会等到执行片边界再收集。执行片约束的是 Actor 让出锁的时机，整轮收集仍要扫描当前根图，其耗时随 Actor 数量、可检查的状态和帧、可达 cell 与回复的数量变化。当前实现没有按固定时间切分标记工作，也没有已验证的 GC 停顿上界。宿主的 `shared_stats()` 可以看到收集轮数、活跃和已回收 cell 数，延迟需结合实际服务负载测量。

查看[根图与回收触发](../architecture/services/服务Shared跨Actor自动回收.md)、[收集器实现](../../src/cel-nested-vm/src/shared_gc.rs#L8)及[争用推迟阈值](../../src/cel-nested-vm/src/shared_resources.rs#L31)。

## 按数据归属选择存储

Actor 内可以继续使用所有原有的普通数据类型。共享缓存、计数和同步各有独立接口，见下表。

| 用途 | 类型和操作 | 原子范围 | 回收和复制成本 |
| --- | --- | --- | --- |
| 一个 Actor 更新的状态、队列或索引 | 私有 `state`、`Vec`、`Map` 以及标准集合 | Handler 独占本 Actor 的回合，成功后提交候选状态 | 普通值随所有者释放。若含 `Shared<T>` 或 `Ref`，收集器会沿可能含句柄的路径查找根。消息和提交的成本见上表。 |
| 一个 Actor 跨回合存储动态键值 | [进程字典 `std_process_dict`](../../stdlib/std/process_dict.cer) | `put`、`get`、`erase` 及整表快照在本 Actor 的执行锁内完成 | 每个 Actor 独立按需分配，退出时释放。字典属于运行时内存，已完成的操作立即生效。 |
| 少量 Actor 要共享一个任意类型的值 | `Shared<T>` 的 `shared_get/set/swap`，整数还有 `shared_add` | 一个 cell 的一次操作。整数加法检查溢出，返回新值 | 纳入本域可达性 GC。复制句柄保留别名，读取普通载荷得到快照。 |
| 高频共享计数器和开关 | `std_atomic` 支持 `bool`、`i64`、`u64` | 每次 load、store、exchange、CAS 和整数 fetch 操作具有顺序一致性。整数 fetch 返回旧值，溢出返回 Err | 数值保存在宿主原子量，Shared GC 不遍历。复制句柄不复制数值。 |
| 多个 Actor 按键读写缓存、索引和路由 | `std_table`，字节快照或编码的 `std_term::Term` | 单键读、写、插入、版本比较更新、删除和计数。批量接口逐键生效 | 使用带读写锁的分片散列表。读出的记录是副本，表内纯数据不进入 Shared 根图。 |
| 多个资源之间需要互斥 | `std_mutex` 的 `try_lock/lock_timeout/unlock` | 所有参与者持同一把锁时，持有回合之间互斥 | 锁由宿主管理。无竞争时直接取得，有竞争的等待者交还工作线程，按队列顺序获得资格。 |

`std_table`、`std_atomic`、`std_mutex` 的句柄当前都以本域的 `u64` 表示，可以通过本地 Actor 消息复制。创建 Actor 拥有资源，创建者显式关闭、退出或运行域关闭会使别名失效。丢掉最后一个句柄不会触发 Shared GC 回收这三种资源。把数值写进文件、网络消息或表行不会延长资源寿命。跨节点访问应给拥有该资源的服务发消息。句柄适用于同一受信运行域，不能作为认证令牌。与此不同，其他 Actor 保留了 `Shared<T>` 时，创建者退出后仍可使用该 cell。

若同域已有 `Shared<T>`，表的使用者仍可能遇到上文描述的同域 GC 停顿。收集器无需扫描表的每一行，也不会通过表行保活任何 Actor 或 cell。读写表时的分片锁、字节复制和关闭大表时的存储释放有各自的成本。

关闭或拥有者退出会立即使表句柄失效。大表的行和桶在同域的后台线程上释放，完成后才归还建表配额。域在首次申请超过 128 行或 1 MiB 的表时准备这条线程。如果只有较小的表，单个拥有者退出时也会检查整批的表数、桶容量和字节数，较大的批次会启动后台释放。后台释放期间，其他 Actor 可以继续运行，释放本身仍会占用 CPU 和内存带宽。

比如账户的余额和版本要一起改时，将相关字段放在同一个表值里。先用 `get_versioned` 取得版本与快照，再用 `compare_exchange` 写回。期间该键若被其他 Actor 修改，或被删除后重新插入，比较会失败，可用新快照重新计算。普通 `get` 后再调用 `put` 有两次独立的原子操作。跨键访问若用互斥锁，所有读写者必须遵守同一约定。Handler 后续失败时，已完成的宿主写入仍然生效。

API、限额和等待语义见[共享表](../api/std_table.md)、[原子量](../api/std_atomic.md)和[互斥锁](../api/std_mutex.md)。

### 一次本地性能对照

以下时间来自 Windows 上的 release CLI。计时在 .cer 函数内部，排除进程启动和建表，前两组各取预热后 9 轮中位数。

| 工作负载 | 中位耗时 |
| --- | --- |
| 单 Actor 连续执行 512 次整数加一 | 按每次更新折算，私有状态 2.17 µs，`std_atomic:fetch_add_u64` 9.25 µs，`shared_add` 48.91 µs。这个测试没有 Actor 之间的竞争。 |
| 循环访问 64 个一字节键，累计读取并检查 512 个一字节值 | 逐条构造键并读取 5.07 ms。每批传入 64 个预先构造的键，遍历放在可挂起的调用函数内为 8.54 ms，放在独立的普通计算函数内为 0.95 ms。 |
| 4 个 Actor 同时收到请求，各对同一个计数器加一 512 次 | 从发出请求到收齐四个回复，7 轮中位数为 `std_atomic` 19.09 ms、`std_table:update_counter` 20.80 ms、`shared_add` 73.49 ms。每轮都核对最终计数。 |
| 关闭 100 万行的表，键 8 字节，值 16 字节 | 同机交替各 3 次。同步释放时 `close` 为 107.79 ms，后台释放时为 45 µs。从开始关闭到再次成功申请全部行数配额分别为 107.84 ms 和 128.16 ms，申请失败后约每毫秒重试一次。 |

## Term 的字节快照

`std_term:term_to_binary` 将动态纯值写为 cel 版本化的 UCT 字节串，`std_term:binary_to_term` 按标签恢复其类型。Binary 可以经表、文件或消息传递。解码器限制字节数、节点数与嵌套深度，默认只允许固定的 atom 集合，业务 atom 用 `binary_to_term_with_atoms` 显式列出。共享表也提供对应的 `put_term`、`get_term`、`get_term_with_atoms`。Term 只表达纯值，语言中的 Actor 状态、闭包、锁和共享 cell 的运行时身份不会随编码迁移。[Term API 和格式](../api/std_term.md)

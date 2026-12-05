# 模块 `std_mutex`

同一运行域内的互斥锁。锁的持有资格属于取得它的 Handler 回合。

同一运行域中的多个 Actor 可以用同一个锁句柄保护一段操作。例如，几处不同的表记录需要一起检查和更新时，所有参与读写的 Handler 都应在操作前取得同一把锁。一次单键更新、计数器自增和 Actor 私有状态可以直接使用各自的接口。

| 调用 | 结果 |
| --- | --- |
| `new() -> Result<u64, String>` | 创建一把空闲锁，返回本运行域的句柄。创建 Actor 退出时关闭。 |
| `try_lock(handle) -> Result<bool, String>` | 立即尝试。取得锁返回 `Ok(true)`。其他回合持锁或已有等待者时返回 `Ok(false)`。 |
| `lock_timeout(handle, timeout_ms) -> Result<bool, String>` | 最多等待指定的毫秒数。取得锁返回 `Ok(true)`，等待到期返回 `Ok(false)`。接受 0 到 86,400,000，0 等价于尝试一次。外层调用取消和执行期限照常生效。 |
| `unlock(handle) -> Result<bool, String>` | 当前持有回合可以释放锁并唤醒下一位等待者，成功返回 `Ok(true)`。其他回合或已经释放的锁返回 `Err`。 |
| `close(handle) -> Result<bool, String>` | 创建 Actor 可以关闭锁，使句柄别名失效，仍在队列中等待的回合收到 `Err`。首次关闭返回 `Ok(true)`，重复关闭返回 `Ok(false)`，其他 Actor 关闭仍存活的锁返回 `Err`。 |

持有资格绑定当前 Handler 回合。同一回合重复取锁返回 `Err`。回合正常结束、失败、取消或 Actor 停止后，其他回合可以取得锁。句柄可以保存在状态里传给下一回合，持有资格会在回合结束时释放。锁与等待队列都由宿主管理，Shared GC 不遍历其中的记录。

无竞争的操作在当前 Actor 执行片内完成。有竞争的限时等待按进入队列的顺序交接，等待者交还工作线程。主动 `unlock` 会通知下一位仍然有效的等待者。宿主时钟处理超时，持有回合自然结束时也由时钟唤醒排队者。实际恢复时刻受时钟精度和调度队列影响。

```cer
fn update(m: u64) -> Result<bool, String> {
    acquired = std_mutex:lock_timeout(m, 50)?;
    if acquired -> begin
        // 在此读写所有参与方共同约定由 m 保护的资源。
        std_mutex:unlock(m)?;
    end end
    return Ok(acquired);
}
```

持锁期间挂起会延后同一把锁的其他使用者。一个持锁 Handler 同步等待另一个也要取得该锁的 Handler 时，两者会互相等待，直至超时或取消。互斥只约束参与者的访问顺序，已经完成的表写入、计数和外部副作用会保留，后续失败不会自动回滚。[Actor 数据所有权与回收](../language/Actor数据所有权与回收.md)

## 导出函数

### `std_mutex:new/0`

```cer
new(): Result<u64, String>
```

创建一把未上锁的互斥锁。创建 Actor 负责关闭，退出时运行时自动关闭。

### `std_mutex:try_lock/1`

```cer
try_lock(handle: u64): Result<bool, String>
```

尝试一次。取得锁返回 Ok(true)，有其他持有者或排队者返回 Ok(false)。

### `std_mutex:lock_timeout/2`

```cer
lock_timeout(handle: u64, timeout_ms: u64): Result<bool, String>
```

最多等待 timeout_ms 毫秒。取得锁返回 Ok(true)，到期返回 Ok(false)，0 表示只尝试一次。

### `std_mutex:unlock/1`

```cer
unlock(handle: u64): Result<bool, String>
```

释放当前 Handler 回合持有的锁并唤醒队首等待者。其他回合调用返回 Err。

### `std_mutex:holder/1`

```cer
holder(handle: u64): Result<Option<u64>, String>
```

查询当前持锁 Actor 的域内 ID。锁空闲或持有回合已退出时返回 `None`。

### `std_mutex:close/1`

```cer
close(handle: u64): Result<bool, String>
```

由创建 Actor 关闭锁，唤醒等待者并使所有别名失效。


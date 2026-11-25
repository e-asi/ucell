# 模块 `std_atomic`

跨 Actor 共享的顺序一致（SeqCst）原子量，支持 bool、i64、u64。

多个 Actor 需要竞争同一个计数器或开关时，可创建一个 `bool`、`i64` 或 `u64` 原子量，把返回的 `u64` 句柄放进消息。接收方操作同一个值。每个实例只保存一个固定宽度标量，创建、读写和关闭均通过受管 Actor 宿主执行，无需 I/O 权限。

| 调用 | 参数 | 成功结果 |
| --- | --- | --- |
| `new_bool`、`new_i64`、`new_u64` | 初值 | 新句柄 |
| `load_bool`、`load_i64`、`load_u64` | 句柄 | 读到的值 |
| `store_bool`、`store_i64`、`store_u64` | 句柄、新值 | `true` |
| `exchange_bool`、`exchange_i64`、`exchange_u64` | 句柄、新值 | 替换前的值 |
| `compare_exchange_bool`、`compare_exchange_i64`、`compare_exchange_u64` | 句柄、期望值、新值 | 相等并完成写入时为 `true`，失配时为 `false` |
| `fetch_add_i64`、`fetch_add_u64` | 句柄、加数 | 加法之前的值 |
| `fetch_sub_i64`、`fetch_sub_u64` | 句柄、减数 | 减法之前的值 |
| `close` | 句柄 | 创建者关闭资源 |

每个函数都返回 `Result<成功类型, String>`。句柄与操作后缀选择的类型须一致。整数加减会检查溢出或下溢，失败的调用返回 `Err`，不会写入结果。`shared_add` 的成功结果是新值，`fetch_add_*` 的成功结果是旧值。[系统原语完整签名](../runtime-api/system-primitives.md#原子量)

一次调用经过 Actor 执行段边界，宿主在读锁下查找句柄，随后直接操作 Rust 原子量并将结果交回当前帧。已关闭的句柄执行读写会得到 `Err`，重复关闭返回 `Ok(false)`。只有一个 Actor 更新的局部计数器可以直接对私有标量进行加法，省去每次宿主调用。[宿主分派](../../src/ucell-nested-vm/src/concurrent.rs) · [原子操作实现](../../src/ucell-nested-vm/src/concurrent/atomic.rs)

## 并发顺序与生命周期

所有读写、交换和比较交换都使用顺序一致内存序（`SeqCst`）。一次比较交换会在同一次原子操作中比较并按条件写入。多个 Actor 申请同一个由 `false` 变 `true` 的开关时，在开关重置前只有一个调用能成功。独立的 `load` 和 `store` 之间允许其他调用插入。复合状态、多个句柄及调用者的 Actor 状态各自提交。

原子量属于创建它的 Actor 所在的本地运行域。创建者显式关闭或退出后，现有句柄均失效。丢弃最后一个句柄后，资源仍由创建者管理。其载荷不会进入 `Shared<T>` 的可达性扫描。同一运行域的 Actor 仍可能因其他数据触发的 Shared GC 暂停。[Actor 数据所有权与回收](../language/Actor数据所有权与回收.md)

```cer
actor Worker {
    on Claim(flag: u64) -> Result<bool, String> {
        return std_atomic:compare_exchange_bool(flag, false, true);
    }
}

fn main() -> Result<bool, String> {
    flag = std_atomic:new_bool(false)?;
    worker = spawn(Worker);
    first = call(worker, Worker::Claim(flag))?;
    second = call(worker, Worker::Claim(flag))?;
    stop(worker, Worker);
    std_atomic:close(flag)?;
    return Ok(first andalso not second);
}
```
同一运行域的 Actor 可通过 u64 句柄访问同一份值。创建者关闭或退出时回收，载荷不进入 Shared 的追踪式 GC。
每次操作通过 Actor 宿主访问一个标量。exchange、fetch_add 和 fetch_sub 返回旧值，比较交换返回是否成功。

## 导出函数

### `std_atomic:new_bool/1`

```cer
new_bool(initial: bool): Result<u64, String>
```

创建初值为 initial 的 bool 原子量，返回本运行域的句柄。

### `std_atomic:load_bool/1`

```cer
load_bool(handle: u64): Result<bool, String>
```

返回当前 bool 值。

### `std_atomic:store_bool/2`

```cer
store_bool(handle: u64, value: bool): Result<bool, String>
```

写入 bool 值，成功返回 true。

### `std_atomic:exchange_bool/2`

```cer
exchange_bool(handle: u64, value: bool): Result<bool, String>
```

写入 bool 值并返回写入前的值。

### `std_atomic:compare_exchange_bool/3`

```cer
compare_exchange_bool(handle: u64, expected: bool, value: bool): Result<bool, String>
```

当前值等于 expected 时写入 value 并返回 true。条件不成立时返回 false。

### `std_atomic:new_i64/1`

```cer
new_i64(initial: i64): Result<u64, String>
```

创建初值为 initial 的 i64 原子量，返回本运行域的句柄。

### `std_atomic:load_i64/1`

```cer
load_i64(handle: u64): Result<i64, String>
```

返回当前 i64 值。

### `std_atomic:store_i64/2`

```cer
store_i64(handle: u64, value: i64): Result<bool, String>
```

写入 i64 值，成功返回 true。

### `std_atomic:exchange_i64/2`

```cer
exchange_i64(handle: u64, value: i64): Result<i64, String>
```

写入 i64 值并返回写入前的值。

### `std_atomic:compare_exchange_i64/3`

```cer
compare_exchange_i64(handle: u64, expected: i64, value: i64): Result<bool, String>
```

当前值等于 expected 时写入 value 并返回 true。条件不成立时返回 false。

### `std_atomic:fetch_add_i64/2`

```cer
fetch_add_i64(handle: u64, delta: i64): Result<i64, String>
```

加上 delta 并返回旧值。超出 i64 范围返回 Err，此次调用不写入。

### `std_atomic:fetch_sub_i64/2`

```cer
fetch_sub_i64(handle: u64, delta: i64): Result<i64, String>
```

减去 delta 并返回旧值。超出 i64 范围返回 Err，此次调用不写入。

### `std_atomic:new_u64/1`

```cer
new_u64(initial: u64): Result<u64, String>
```

创建初值为 initial 的 u64 原子量，返回本运行域的句柄。

### `std_atomic:load_u64/1`

```cer
load_u64(handle: u64): Result<u64, String>
```

返回当前 u64 值。

### `std_atomic:store_u64/2`

```cer
store_u64(handle: u64, value: u64): Result<bool, String>
```

写入 u64 值，成功返回 true。

### `std_atomic:exchange_u64/2`

```cer
exchange_u64(handle: u64, value: u64): Result<u64, String>
```

写入 u64 值并返回写入前的值。

### `std_atomic:compare_exchange_u64/3`

```cer
compare_exchange_u64(handle: u64, expected: u64, value: u64): Result<bool, String>
```

当前值等于 expected 时写入 value 并返回 true。条件不成立时返回 false。

### `std_atomic:fetch_add_u64/2`

```cer
fetch_add_u64(handle: u64, delta: u64): Result<u64, String>
```

加上 delta 并返回旧值。超出 u64 范围返回 Err，此次调用不写入。

### `std_atomic:fetch_sub_u64/2`

```cer
fetch_sub_u64(handle: u64, delta: u64): Result<u64, String>
```

减去 delta 并返回旧值。超出 u64 范围返回 Err，此次调用不写入。

### `std_atomic:close/1`

```cer
close(handle: u64): Result<bool, String>
```

创建者关闭原子量，所有别名同时失效。


# 模块 `time`

异步定时器与单调时钟模块（调用自动推导挂起）。

## 导出函数

### `time:sleep_ms/1`

```cer
sleep_ms(ms: u64): void
```

异步休眠指定的毫秒数（不阻塞调度器线程）。

### `time:monotonic_ms/0`

```cer
monotonic_ms(): u64
```

返回单调递增的毫秒级时间戳，用于耗时计算与超时控制。

### `time:monotonic_us/0`

```cer
monotonic_us(): u64
```

返回当前进程上下文的单调微秒计数，用于计算间隔。

### `time:monotonic_ns/0`

```cer
monotonic_ns(): u64
```

返回进程上下文的单调计数，单位为纳秒。实际分辨率由宿主时钟决定。

### `time:unix_ms/0`

```cer
unix_ms(): i64
```

返回自 Unix 纪元起的有符号毫秒数，系统校时可使时间倒退。

### `time:convert_time_unit/3`

```cer
convert_time_unit(ticks: i64, from: atom, to: atom): Result<i64, String>
```

在秒、毫秒、微秒和纳秒间转换。降低精度时向负无穷取整。

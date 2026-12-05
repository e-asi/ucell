# 模块 `std_time`

异步定时器与单调时钟模块（调用自动推导挂起）。

## 导出函数

### `std_time:sleep_ms/1`

```cer
sleep_ms(ms: u64): void
```

异步休眠指定的毫秒数（不阻塞调度器线程）。

### `std_time:monotonic_ms/0`

```cer
monotonic_ms(): u64
```

返回单调递增的毫秒级时间戳，用于耗时计算与超时控制。

### `std_time:monotonic_us/0`

```cer
monotonic_us(): u64
```

返回当前进程上下文的单调微秒计数，用于计算间隔。

### `std_time:monotonic_ns/0`

```cer
monotonic_ns(): u64
```

返回当前进程上下文的单调计数，单位为纳秒。实际分辨率由宿主时钟决定。

### `std_time:unix_ms/0`

```cer
unix_ms(): i64
```

返回自 Unix 纪元起的有符号毫秒数，系统校时可使时间倒退。


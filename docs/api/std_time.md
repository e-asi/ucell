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


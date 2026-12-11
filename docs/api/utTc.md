# 模块 `utTc`

测量回调的单调时间、延迟分布、吞吐量和调用方指定的内存指标。
时间以纳秒输出，耗时包含回调分派、计时边界和实际挂起等待。短工作负载可先合并成批次。

## 导出类型

### `struct Stats`

```cer
struct Stats { count: u64, wall_ns: u64, min_ns: u64, max_ns: u64, sum_ns: u64, avg_ns: u64, p50_ns: u64, p90_ns: u64, p95_ns: u64, p99_ns: u64, ops_per_second: Option<u64> }
```

`wall_ns` 包含被测批次的采样开销。吞吐量按样本数除以墙钟耗时向下取整。

### `struct Memory`

```cer
struct Memory { before_bytes: u64, after_bytes: u64, retained_bytes: u64, released_bytes: u64 }
```

保存采样前后的字节数。retained_bytes 记录净增加量，released_bytes 记录净减少量。

### `struct Timed<T>`

```cer
struct Timed<T> { elapsed_ns: u64, value: T }
```

保存回调的返回值和单调时钟测得的纳秒耗时。

### `struct Measured<T>`

```cer
struct Measured<T> { memory: Memory, value: T }
```

保存一次回调的返回值以及调用者提供的内存采样差值。

### `struct TimedMemory<T>`

```cer
struct TimedMemory<T> { elapsed_ns: u64, memory: Memory, value: T }
```

保存回调返回值、单调时钟耗时（纳秒）和计时窗口外采样的内存变化。

## Actor

### `actor MeasureWorker`（version 1）

- `Run(iterations: u64, job: Fn<Result<u64, String>>): Result<Vec<u64>, String>`

## 导出函数

### `utTc:tc/1`

```cer
tc<T>(job: Fn<Result<T, String>>): Result<Timed<T>, String>
```

测量单次回调，返回耗时和回调结果。

### `utTc:tc/2`

```cer
tc<A, T>(job: Fn<A, Result<T, String>>, argument: A): Result<Timed<T>, String>
```

以一个参数运行回调并测量耗时。

### `utTc:tc/3`

```cer
tc(iterations: u64, warmup: u64, job: Fn<Result<u64, String>>): Result<Stats, String>
```

用相同路径预热和采样。预热和最终统计位于测量窗口之外。

### `utTc:tc_parallel/4`

```cer
tc_parallel(workers: u64, iterations: u64, timeout_ms: u64, job: Fn<Result<u64, String>>): Result<Stats, String>
```

并发采样的墙钟窗口从发出第一条请求到收齐回复，单条耗时由执行回调的 Actor 采集。

### `utTc:summarize/2`

```cer
summarize(durations: Vec<u64>, wall: u64): Result<Stats, String>
```

按最近秩计算百分位。墙钟耗时为零时，吞吐量返回 `None`。

### `utTc:tm/3`

```cer
tm<T>(job: Fn<Result<T, String>>, before: Fn<Result<u64, String>>, after: Fn<Result<u64, String>>): Result<Measured<T>, String>
```

采样执行前后的内存，返回同一采样口径下的差值和回调结果。

### `utTc:tmc/3`

```cer
tmc<T>(job: Fn<Result<T, String>>, before: Fn<Result<u64, String>>, after: Fn<Result<u64, String>>): Result<TimedMemory<T>, String>
```

同时测量内存与耗时。内存采样位于计时窗口之外。

### `utTc:table_bytes/0`

```cer
table_bytes(): Result<u64, String>
```

返回同域共享表的逻辑行载荷字节数。

### `utTc:compare/2`

```cer
compare(base: Stats, candidate: Stats): Option<u64>
```

将候选的墙钟耗时换算为基线耗时的整数百分比。样本数不同、基线为零或乘法超限时返回 None。

### `utTc:to_file/2`

```cer
to_file(path: String, report: String): Result<u64, String>
```

将报告文本追加到路径指定的文件，返回写入的字节数。

### `utTc:to_shell/1`

```cer
to_shell(report: String): void
```

将报告文本原样写到当前程序的标准输出。

# 模块 `std_ut_tc`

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

### `struct Timed<T>`

```cer
struct Timed<T> { elapsed_ns: u64, value: T }
```

### `struct Measured<T>`

```cer
struct Measured<T> { memory: Memory, value: T }
```

### `struct TimedMemory<T>`

```cer
struct TimedMemory<T> { elapsed_ns: u64, memory: Memory, value: T }
```

## Actor

### `actor MeasureWorker`（version 1）

- `Run(iterations: u64, job: Fn<Result<u64, String>>): Result<Vec<u64>, String>`

## 导出函数

### `std_ut_tc:tc__cel_arity_1/1`

```cer
tc__cel_arity_1<T>(job: Fn<Result<T, String>>): Result<Timed<T>, String>
```

### `std_ut_tc:tc__cel_arity_2/2`

```cer
tc__cel_arity_2<A, T>(job: Fn<A, Result<T, String>>, argument: A): Result<Timed<T>, String>
```

### `std_ut_tc:tc__cel_arity_3/3`

```cer
tc__cel_arity_3(iterations: u64, warmup: u64, job: Fn<Result<u64, String>>): Result<Stats, String>
```

### `std_ut_tc:tc_parallel/4`

```cer
tc_parallel(workers: u64, iterations: u64, timeout_ms: u64, job: Fn<Result<u64, String>>): Result<Stats, String>
```

并发采样的墙钟窗口从发出第一条请求到收齐回复，单条耗时由执行回调的 Actor 采集。

### `std_ut_tc:summarize/2`

```cer
summarize(durations: Vec<u64>, wall: u64): Result<Stats, String>
```

按最近秩计算百分位。墙钟耗时为零时，吞吐量返回 `None`。

### `std_ut_tc:tm/3`

```cer
tm<T>(job: Fn<Result<T, String>>, before: Fn<Result<u64, String>>, after: Fn<Result<u64, String>>): Result<Measured<T>, String>
```

采样执行前后的内存，返回同一采样口径下的差值和回调结果。

### `std_ut_tc:tmc/3`

```cer
tmc<T>(job: Fn<Result<T, String>>, before: Fn<Result<u64, String>>, after: Fn<Result<u64, String>>): Result<TimedMemory<T>, String>
```

同时测量内存与耗时。内存采样位于计时窗口之外。

### `std_ut_tc:table_bytes/0`

```cer
table_bytes(): Result<u64, String>
```

返回同域共享表的逻辑行载荷字节数。

### `std_ut_tc:compare/2`

```cer
compare(base: Stats, candidate: Stats): Option<u64>
```

### `std_ut_tc:to_file/2`

```cer
to_file(path: String, report: String): Result<u64, String>
```

### `std_ut_tc:to_shell/1`

```cer
to_shell(report: String): void
```


# 模块 `std_timer`

仿 Erlang `timer` 的异步定时、时间单位换算与截止时间工具模块。

Actor 内部延时投递请直接使用内建原语：
- `tref: u64 = send_after(delay_ms, self(MyActor), MyActor::Tick(1))`
- `cancelled: bool = cancel_timer(tref)`

## 导出函数

### `std_timer:sleep/1`

```cer
sleep(ms: u64): void
```

挂起当前任务/Actor 至少 `ms` 毫秒（不阻塞调度器线程），对应 Erlang `timer:sleep/1`。

### `std_timer:seconds/1`

```cer
seconds(n: u64): u64
```

将秒换算为毫秒，对应 Erlang `timer:seconds/1`。

### `std_timer:minutes/1`

```cer
minutes(n: u64): u64
```

将分钟换算为毫秒，对应 Erlang `timer:minutes/1`。

### `std_timer:hours/1`

```cer
hours(n: u64): u64
```

将小时换算为毫秒，对应 Erlang `timer:hours/1`。

### `std_timer:hms/3`

```cer
hms(h: u64, m: u64, s: u64): u64
```

将 `{时, 分, 秒}` 换算为毫秒，对应 Erlang `timer:hms/3`。

### `std_timer:monotonic_ms/0`

```cer
monotonic_ms(): u64
```

读取单调递增毫秒时钟。

### `std_timer:monotonic_us/0`

```cer
monotonic_us(): u64
```

读取单调递增微秒时钟。

### `std_timer:unix_ms/0`

```cer
unix_ms(): i64
```

读取 Unix 纪元毫秒时间戳。

### `std_timer:elapsed_ms/1`

```cer
elapsed_ms(start_ms: u64): u64
```

计算自 `start_ms` 以来经过的毫秒数。

### `std_timer:elapsed_us/1`

```cer
elapsed_us(start_us: u64): u64
```

计算自 `start_us` 以来经过的微秒数。

### `std_timer:deadline_ms/1`

```cer
deadline_ms(timeout_ms: u64): u64
```

计算从当前时刻起 `timeout_ms` 毫秒后的单调截止时间戳。

### `std_timer:remaining_ms/1`

```cer
remaining_ms(deadline: u64): u64
```

计算距离单调截止时间 `deadline` 的剩余毫秒数（已过期返回 0）。

### `std_timer:is_expired/1`

```cer
is_expired(deadline: u64): bool
```

判断单调截止时间 `deadline` 是否已过期。


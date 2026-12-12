# 模块 `gen_statem`

类型化 Actor 状态机辅助函数。Handler 使用 gen_statem:call/2,3 或 cast/2 收发事件。
状态变化时先重新处理推迟队列，取完后再接收新事件。

## 导出类型

### `struct Machine<S, E>`

```cer
struct Machine<S, E> { phase: S, deferred: Vec<E>, ready: Vec<E>, generation: u64, timer: Option<u64> }
```

phase 是当前状态。generation 标识状态实例，用于识别已入队的旧超时消息。

## 导出函数

### `gen_statem:new/1`

```cer
new<S, E>(initial: S): Machine<S, E>
```

创建状态机，以显式类型标注给出状态和事件类型。

### `gen_statem:postpone/2`

```cer
postpone<S, E>(event: E, machine: Machine<S, E>): Machine<S, E>
```

暂存当前事件。下次实际改变状态时，同批事件按原顺序进入待处理队列。

### `gen_statem:next_state/2`

```cer
next_state<S, E>(next: S, machine: Machine<S, E>): Machine<S, E>
```

改变状态，取消旧定时器并使已排队的旧超时失效。相同状态保留推迟队列和计时器。

### `gen_statem:next_event/1`

```cer
next_event<S, E>(machine: Machine<S, E>): {Option<E>, Machine<S, E>}
```

每次消费一个已释放事件，返回事件和更新后的机器。None 表示当前没有可重放事件。

### `gen_statem:arm_timeout/2`

```cer
arm_timeout<S, E>(timer: u64, machine: Machine<S, E>): Machine<S, E>
```

保存 send_after 返回的计时器引用；重设时取消旧计时器。
消息应携带 timeout_generation(machine)；换状态后用 accepts_timeout 检查。

### `gen_statem:timeout_generation/1`

```cer
timeout_generation<S, E>(machine: Machine<S, E>): u64
```

调用 send_after 前取下次定时器代号；随后用 arm_timeout 提交返回的引用。

### `gen_statem:accepts_timeout/2`

```cer
accepts_timeout<S, E>(generation: u64, machine: Machine<S, E>): bool
```

只接受与当前状态实例对应的超时。

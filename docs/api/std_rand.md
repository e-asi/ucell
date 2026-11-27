# 模块 `std_rand`

仿 Erlang `rand` 的纯 `.cer` 高速伪随机数模块（Xorshift64，100% 走 Cranelift JIT）。

采用显式状态 `State`（对齐 Erlang `rand:uniform_s/2`），无全局锁、支持确定性复现。

## 导出类型

### `struct State`

```cer
struct State { seed: u64 }
```

伪随机数生成器状态。

## 导出函数

### `std_rand:seed/1`

```cer
seed(s: u64): State
```

用指定 64 位种子初始化随机状态，对应 Erlang `rand:seed_s/2`。

### `std_rand:next_u64/1`

```cer
next_u64(st: State): {u64, State}
```

生成下一个 64 位无符号随机整数（Xorshift64 步进，纯位运算无溢出）。

### `std_rand:uniform_n/2`

```cer
uniform_n(n: u64, st: State): {u64, State}
```

返回闭区间 `[1, n]` 内的随机整数（`n == 0` 返回 0），对应 Erlang `rand:uniform_s/2`。

### `std_rand:uniform_range/3`

```cer
uniform_range(lo: u64, hi: u64, st: State): {u64, State}
```

返回闭区间 `[lo, hi]` 内的无符号随机整数（若 `lo >= hi` 返回 `lo`）。

### `std_rand:chance/2`

```cer
chance(percent: u64, st: State): {bool, State}
```

以 `percent`%（0..=100）的概率返回 `true`，适合游戏掉落/暴击判定。

### `std_rand:shuffle/2`

```cer
shuffle<T>(xs: Vec<T>, st: State): {Vec<T>, State}
```

Fisher-Yates 原地洗牌并返回新序列。

### `std_rand:pick/2`

```cer
pick<T>(xs: Vec<T>, st: State): {Option<T>, State}
```

从序列中随机抽取一个元素，空序列返回 `None`。


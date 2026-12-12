# 模块 `option`

`Option<T>` 可选值辅助模块。

## 导出函数

### `option:is_some/1`

```cer
is_some<T>(opt: Option<T>): bool
```

当值为 `Some(_)` 时返回 `true`。

### `option:is_none/1`

```cer
is_none<T>(opt: Option<T>): bool
```

当值为 `None` 时返回 `true`。

### `option:unwrap_or/2`

```cer
unwrap_or<T>(opt: Option<T>, fallback: T): T
```

取出 `Some(v)` 中的值；若为 `None` 则返回默认值 `fallback`。

### `option:or_else/2`

```cer
or_else<T>(primary: Option<T>, fallback: Option<T>): Option<T>
```

若 `primary` 为 `Some` 则原样返回，否则返回备选 `fallback`。

### `option:map/2`

```cer
map<T, U>(f: Fn<T, U>, value: Option<T>): Option<U>
```

对 Some 中的值应用 f，None 原样传播。

### `option:and_then/2`

```cer
and_then<T, U>(f: Fn<T, Option<U>>, value: Option<T>): Option<U>
```

串联可能返回 None 的操作，仅在值存在时调用 f。

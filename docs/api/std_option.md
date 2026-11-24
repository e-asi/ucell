# 模块 `std_option`

`Option<T>` 可选值辅助模块。

## 导出函数

### `std_option:is_some/1`

```cer
is_some<T>(opt: Option<T>): bool
```

当值为 `Some(_)` 时返回 `true`。

### `std_option:is_none/1`

```cer
is_none<T>(opt: Option<T>): bool
```

当值为 `None` 时返回 `true`。

### `std_option:unwrap_or/2`

```cer
unwrap_or<T>(opt: Option<T>, fallback: T): T
```

取出 `Some(v)` 中的值；若为 `None` 则返回默认值 `fallback`。

### `std_option:or_else/2`

```cer
or_else<T>(primary: Option<T>, fallback: Option<T>): Option<T>
```

若 `primary` 为 `Some` 则原样返回，否则返回备选 `fallback`。


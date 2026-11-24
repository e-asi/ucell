# 模块 `std_result`

`Result<T, E>` 结果与错误处理辅助模块。

## 导出函数

### `std_result:is_ok/1`

```cer
is_ok<T, E>(res: Result<T, E>): bool
```

当结果为 `Ok(_)` 时返回 `true`。

### `std_result:is_err/1`

```cer
is_err<T, E>(res: Result<T, E>): bool
```

当结果为 `Err(_)` 时返回 `true`。

### `std_result:unwrap_or/2`

```cer
unwrap_or<T, E>(res: Result<T, E>, fallback: T): T
```

取出 `Ok(v)` 中的值；若为 `Err(_)` 则返回默认值 `fallback`。

### `std_result:ok/1`

```cer
ok<T, E>(res: Result<T, E>): Option<T>
```

将 `Result<T, E>` 转为 `Option<T>`，丢弃错误信息。

### `std_result:err/1`

```cer
err<T, E>(res: Result<T, E>): Option<E>
```

将 `Result<T, E>` 转为 `Option<E>`，丢弃成功值。


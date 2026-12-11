# 模块 `result`

`Result<T, E>` 结果与错误处理辅助模块。

## 导出函数

### `result:is_ok/1`

```cer
is_ok<T, E>(res: Result<T, E>): bool
```

当结果为 `Ok(_)` 时返回 `true`。

### `result:is_err/1`

```cer
is_err<T, E>(res: Result<T, E>): bool
```

当结果为 `Err(_)` 时返回 `true`。

### `result:unwrap_or/2`

```cer
unwrap_or<T, E>(res: Result<T, E>, fallback: T): T
```

取出 `Ok(v)` 中的值；若为 `Err(_)` 则返回默认值 `fallback`。

### `result:ok/1`

```cer
ok<T, E>(res: Result<T, E>): Option<T>
```

将 `Result<T, E>` 转为 `Option<T>`，丢弃错误信息。

### `result:err/1`

```cer
err<T, E>(res: Result<T, E>): Option<E>
```

将 `Result<T, E>` 转为 `Option<E>`，丢弃成功值。

### `result:map/2`

```cer
map<T, U, E>(f: Fn<T, U>, value: Result<T, E>): Result<U, E>
```

转换成功值，原样传播错误。

### `result:map_err/2`

```cer
map_err<T, E, F>(f: Fn<E, F>, value: Result<T, E>): Result<T, F>
```

转换错误值，原样传播成功结果。

### `result:and_then/2`

```cer
and_then<T, U, E>(f: Fn<T, Result<U, E>>, value: Result<T, E>): Result<U, E>
```

将成功值传给下一步可能失败的操作。

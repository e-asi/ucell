# 模块 `test`

单元测试断言辅助模块。

## 导出函数

### `test:assert_true/2`

```cer
assert_true(cond: bool, msg: String): Result<bool, String>
```

断言条件为 `true`，失败时返回 `Err(msg)`。

### `test:assert_false/2`

```cer
assert_false(cond: bool, msg: String): Result<bool, String>
```

断言条件为 `false`，失败时返回 `Err(msg)`。

### `test:assert_eq_i64/3`

```cer
assert_eq_i64(actual: i64, expected: i64, msg: String): Result<bool, String>
```

断言两个 `i64` 值相等，失败时返回 `Err(msg)`。

### `test:assert_eq_u64/3`

```cer
assert_eq_u64(actual: u64, expected: u64, msg: String): Result<bool, String>
```

断言两个 `u64` 值相等，失败时返回 `Err(msg)`。

### `test:assert_eq_bool/3`

```cer
assert_eq_bool(actual: bool, expected: bool, msg: String): Result<bool, String>
```

断言两个 `bool` 值相等，失败时返回 `Err(msg)`。

### `test:assert_eq_str/3`

```cer
assert_eq_str(actual: String, expected: String, msg: String): Result<bool, String>
```

断言两个 `String` 值相等，失败时返回 `Err(msg)`。

### `test:assert_eq/3`

```cer
assert_eq<T>(actual: T, expected: T, msg: String): Result<bool, String>
```

比较两个同型值。失败消息包含实际值和期望值的结构化表示。

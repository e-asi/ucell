# 模块 `std_io`

标准输出（stdout）打印模块。

## 导出函数

### `std_io:write/1`

```cer
write(s: String): void
```

向标准输出写入字符串（不换行）。

### `std_io:println/1`

```cer
println(s: String): void
```

向标准输出写入字符串并换行。

### `std_io:write_i64/1`

```cer
write_i64(n: i64): void
```

向标准输出写入 `i64` 整数（不换行）。

### `std_io:println_i64/1`

```cer
println_i64(n: i64): void
```

向标准输出写入 `i64` 整数并换行。

### `std_io:write_u64/1`

```cer
write_u64(n: u64): void
```

向标准输出写入 `u64` 无符号整数（不换行）。

### `std_io:println_u64/1`

```cer
println_u64(n: u64): void
```

向标准输出写入 `u64` 无符号整数并换行。

### `std_io:write_bool/1`

```cer
write_bool(b: bool): void
```

向标准输出写入布尔值（不换行）。

### `std_io:println_bool/1`

```cer
println_bool(b: bool): void
```

向标准输出写入布尔值并换行。


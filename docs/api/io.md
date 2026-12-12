# 模块 `io`

标准输出（stdout）打印模块。

## 导出类型

### `enum Device`

```cer
enum Device {
    Stdout,
    Stderr,
    File(file::File)
}
```

可写输出设备。文件设备沿用 file:open/2 返回的句柄。

## 导出函数

### `io:write/1`

```cer
write(s: String): void
```

向标准输出写入字符串（不换行）。

### `io:println/1`

```cer
println(s: String): void
```

向标准输出写入字符串并换行。

### `io:write_i64/1`

```cer
write_i64(n: i64): void
```

向标准输出写入 `i64` 整数（不换行）。

### `io:println_i64/1`

```cer
println_i64(n: i64): void
```

向标准输出写入 `i64` 整数并换行。

### `io:write_u64/1`

```cer
write_u64(n: u64): void
```

向标准输出写入 `u64` 无符号整数（不换行）。

### `io:println_u64/1`

```cer
println_u64(n: u64): void
```

向标准输出写入 `u64` 无符号整数并换行。

### `io:write_bool/1`

```cer
write_bool(b: bool): void
```

向标准输出写入布尔值（不换行）。

### `io:println_bool/1`

```cer
println_bool(b: bool): void
```

向标准输出写入布尔值并换行。

### `io:format/2`

```cer
format<A>(pattern: String, args: A): void
```

按格式串将参数写入当前输出，换行使用 `~n`。保留原值时对拥有型参数使用 clone。

### `io:put_chars/1`

```cer
put_chars(text: String): void
```

原样写入 UTF-8 文本。

### `io:nl/0`

```cer
nl(): void
```

在当前输出写入一个换行符。

### `io:format/1`

```cer
format(pattern: String): void
```

写入没有数据参数的格式串。

### `io:get_line/1`

```cer
get_line(prompt: String): Result<Option<String>, String>
```

输出提示后读取一行 UTF-8 文本，保留换行符。EOF 返回 Ok(None)。

### `io:get_chars/2`

```cer
get_chars(prompt: String, count: u64): Result<Option<String>, String>
```

最多读取 count 个 Unicode 标量。文件结束前的短读保留实际文本。

### `io:put_chars/2`

```cer
put_chars(device: Device, text: String): Result<bool, String>
```

向指定设备写文本。文件和标准错误的写入失败以 Err 返回。

### `io:format/3`

```cer
format<A>(device: Device, pattern: String, args: A): Result<bool, String>
```

将格式化结果写入指定设备，多个参数可以具有不同类型。

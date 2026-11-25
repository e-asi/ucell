# 模块 `std_fs`

受控异步文件 I/O 模块（运行时需启用 `--allow-io`，可用 `--io-root` 限定根目录）。

## 导出函数

### `std_fs:read/1`

```cer
read(path: String): Result<Binary, String>
```

使用 512 KiB 读取上限。宿主限额更低时用 read_limited。返回 `Binary`。

### `std_fs:read_text/1`

```cer
read_text(path: String): Result<String, String>
```

使用 512 KiB 读取上限。宿主限额更低时用 read_text_limited。返回 `String`。

### `std_fs:write/2`

```cer
write(path: String, data: Binary): Result<u64, String>
```

将 `Binary` 字节内容写入文件，返回写入字节数。

### `std_fs:write_text/2`

```cer
write_text(path: String, text: String): Result<u64, String>
```

将 UTF-8 文本写入文件，返回写入字节数。

### `std_fs:read_timeout/3`

```cer
read_timeout(path: String, max_bytes: u64, timeout_ms: u64): Result<Binary, String>
```

限量读取文件。使用毫秒超时。

### `std_fs:read_text_timeout/3`

```cer
read_text_timeout(path: String, max_bytes: u64, timeout_ms: u64): Result<String, String>
```

限量读取 UTF-8 文本。使用毫秒超时。

### `std_fs:write_timeout/3`

```cer
write_timeout(path: String, bytes: Binary, timeout_ms: u64): Result<u64, String>
```

写入原始字节。使用毫秒超时。

### `std_fs:write_text_timeout/3`

```cer
write_text_timeout(path: String, text: String, timeout_ms: u64): Result<u64, String>
```

写入 UTF-8 文本。使用毫秒超时。

### `std_fs:append/2`

```cer
append(path: String, bytes: Binary): Result<u64, String>
```

追加字节并返回本次写入的字节数，文件不存在时创建。

### `std_fs:append_timeout/3`

```cer
append_timeout(path: String, bytes: Binary, timeout_ms: u64): Result<u64, String>
```

追加字节并返回本次写入的字节数，文件不存在时创建。使用毫秒超时。

### `std_fs:append_text/2`

```cer
append_text(path: String, text: String): Result<u64, String>
```

追加 UTF-8 文本并返回本次写入的字节数，文件不存在时创建。

### `std_fs:append_text_timeout/3`

```cer
append_text_timeout(path: String, text: String, timeout_ms: u64): Result<u64, String>
```

追加 UTF-8 文本并返回本次写入的字节数，文件不存在时创建。使用毫秒超时。

### `std_fs:size/1`

```cer
size(path: String): Result<u64, String>
```

返回普通文件当前的字节数。

### `std_fs:size_timeout/2`

```cer
size_timeout(path: String, timeout_ms: u64): Result<u64, String>
```

返回普通文件当前的字节数。使用毫秒超时。

### `std_fs:read_range/3`

```cer
read_range(path: String, offset: u64, max_bytes: u64): Result<Binary, String>
```

从字节偏移开始读至多 max_bytes 个字节，EOF 返回空 Binary。

### `std_fs:read_range_timeout/4`

```cer
read_range_timeout(path: String, offset: u64, max_bytes: u64, timeout_ms: u64): Result<Binary, String>
```

从字节偏移开始读至多 max_bytes 个字节，EOF 返回空 Binary。使用毫秒超时。

### `std_fs:read_limited/2`

```cer
read_limited(path: String, max_bytes: u64): Result<Binary, String>
```

按调用者指定的字节上限读取。

### `std_fs:read_text_limited/2`

```cer
read_text_limited(path: String, max_bytes: u64): Result<String, String>
```

按调用者指定的字节上限读取。


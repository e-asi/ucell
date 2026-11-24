# 模块 `std_fs`

受控异步文件 I/O 模块（运行时需启用 `--allow-io`，可用 `--io-root` 限定根目录）。

## 导出函数

### `std_fs:read/1`

```cer
read(path: String): Result<Binary, String>
```

读取文件原始字节内容为 `Binary`。

### `std_fs:read_text/1`

```cer
read_text(path: String): Result<String, String>
```

读取 UTF-8 文本文件内容为 `String`。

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


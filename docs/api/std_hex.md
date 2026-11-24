# 模块 `std_hex`

十六进制编解码与 `Binary` 拼接模块。

## 导出函数

### `std_hex:encode/1`

```cer
encode(bytes: Binary): String
```

将 `Binary` 字节串编码为小写十六进制字符串。

### `std_hex:decode/1`

```cer
decode(text: String): Result<Binary, String>
```

将十六进制字符串解码为 `Binary` 字节串。

### `std_hex:concat/2`

```cer
concat(a: Binary, b: Binary): Result<Binary, String>
```

拼接两个 `Binary` 字节串。

### `std_hex:concat_parts/1`

```cer
concat_parts(parts: Vec<Binary>): Result<Binary, String>
```

按顺序批量拼接多个 `Binary` 片段。


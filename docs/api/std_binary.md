# 模块 `std_binary`

二进制字节串的边界检查、拼接与编码。

## 导出函数

### `std_binary:length/1`

```cer
length(bytes: Binary): u64
```

返回字节数。

### `std_binary:is_empty/1`

```cer
is_empty(bytes: Binary): bool
```

判断是否为空。

### `std_binary:at/2`

```cer
at(bytes: Binary, index: u64): Option<u64>
```

按从零开始的偏移读取字节，越界返回 None。

### `std_binary:slice/3`

```cer
slice(bytes: Binary, start: u64, stop: u64): Option<Binary>
```

返回半开字节区间 [start, stop)，越界或倒序返回 None。

### `std_binary:concat/2`

```cer
concat(left: Binary, right: Binary): Result<Binary, String>
```

拼接两个 Binary，超出 codec 长度限额时报执行错误。

### `std_binary:concat_parts/1`

```cer
concat_parts(parts: Vec<Binary>): Result<Binary, String>
```

依次拼接多个 Binary。

### `std_binary:to_hex/1`

```cer
to_hex(bytes: Binary): String
```

编码为小写十六进制。

### `std_binary:from_hex/1`

```cer
from_hex(text: String): Result<Binary, String>
```

解码偶数个十六进制字符。

### `std_binary:to_utf8/1`

```cer
to_utf8(bytes: Binary): Result<String, String>
```

将 UTF-8 字节串解码为字符串。

### `std_binary:from_utf8/1`

```cer
from_utf8(text: String): Binary
```

获取字符串的 UTF-8 字节串。

### `std_binary:base64_encode/1`

```cer
base64_encode(bytes: Binary): String
```

使用标准字母表编码 Base64，末尾按需添加填充。

### `std_binary:base64_decode/1`

```cer
base64_decode(text: String): Result<Binary, String>
```

解码带标准填充的 Base64。非法字符、空白或错误的填充返回 Err。

### `std_binary:base64url_encode/1`

```cer
base64url_encode(bytes: Binary): String
```

使用 URL 安全字母表编码 Base64，省略填充。

### `std_binary:base64url_decode/1`

```cer
base64url_decode(text: String): Result<Binary, String>
```

解码无填充的 URL 安全 Base64。非法输入返回 Err。

### `std_binary:find/2`

```cer
find(bytes: Binary, pattern: Binary): Option<u64>
```

返回首次匹配的字节偏移。空模式匹配偏移 0。

### `std_binary:starts_with/2`

```cer
starts_with(bytes: Binary, prefix: Binary): bool
```

按原始字节比较前缀。

### `std_binary:ends_with/2`

```cer
ends_with(bytes: Binary, suffix: Binary): bool
```

按原始字节比较后缀。


# 模块 `std_string`

UTF-8 字符串常用工具模块。

## 导出函数

### `std_string:length/1`

```cer
length(s: String): u64
```

返回字符串的 UTF-8 字节长度。

### `std_string:is_empty/1`

```cer
is_empty(s: String): bool
```

判断字符串是否为空。

### `std_string:eq/2`

```cer
eq(a: String, b: String): bool
```

比较两个字符串是否逐字节相等。

### `std_string:concat/2`

```cer
concat(a: String, b: String): String
```

拼接两个字符串。

### `std_string:contains/2`

```cer
contains(s: String, sub: String): bool
```

判断字符串是否包含指定子串。

### `std_string:starts_with/2`

```cer
starts_with(s: String, prefix: String): bool
```

判断字符串是否以指定前缀开头。

### `std_string:ends_with/2`

```cer
ends_with(s: String, suffix: String): bool
```

判断字符串是否以指定后缀结尾。

### `std_string:find/2`

```cer
find(s: String, sub: String): Option<u64>
```

查找子串首次出现的 UTF-8 字节偏移，未找到返回 `None`。

### `std_string:slice/3`

```cer
slice(s: String, start: u64, stop: u64): String
```

按 UTF-8 字节区间 `[start, stop)` 切片字符串。

### `std_string:repeat/2`

```cer
repeat(s: String, count: u64): String
```

将字符串重复拼接 `count` 次。

### `std_string:join/2`

```cer
join(parts: Vec<String>, sep: String): String
```

使用分隔符 `sep` 连接字符串向量中的所有元素。

### `std_string:to_bytes/1`

```cer
to_bytes(s: String): Binary
```

将字符串编码为 UTF-8 `Binary` 字节串。

### `std_string:to_binary/1`

```cer
to_binary(s: String): Binary
```

`to_bytes/1` 的别名，将字符串转为 UTF-8 `Binary`（便于配合二进制推导使用）。

### `std_string:from_bytes/1`

```cer
from_bytes(bytes: Binary): Result<String, String>
```

将 UTF-8 `Binary` 字节串解码为 `String`。

### `std_string:from_binary/1`

```cer
from_binary(bytes: Binary): Result<String, String>
```

`from_bytes/1` 的别名，将 UTF-8 `Binary` 解码为 `String`。

### `std_string:trim/1`

```cer
trim(text: String): String
```

去掉两端的 Unicode 空白。

### `std_string:lower_ascii/1`

```cer
lower_ascii(text: String): String
```

将 ASCII 大写字母转为小写，保留其他字符。

### `std_string:upper_ascii/1`

```cer
upper_ascii(text: String): String
```

将 ASCII 小写字母转为大写，保留其他字符。


# 模块 `std_uri_string`

仿 Erlang `uri_string` 的纯 `.cer` RFC 3986 URI 解析、重组与百分比编解码模块。

## 导出函数

### `std_uri_string:is_unreserved/1`

```cer
is_unreserved(b: u64): bool
```

### `std_uri_string:hex_digit/1`

```cer
hex_digit(v: u64): String
```

### `std_uri_string:from_hex_byte/1`

```cer
from_hex_byte(b: u64): Option<u64>
```

### `std_uri_string:percent_encode/1`

```cer
percent_encode(text: String): String
```

RFC 3986 百分比编码，保留 `A-Z a-z 0-9 - . _ ~`。

### `std_uri_string:percent_decode/1`

```cer
percent_decode(text: String): Result<String, String>
```

RFC 3986 百分比解码（同时支持 UTF-8 字节序列），非法转义返回 `Err`。

### `std_uri_string:parse/1`

```cer
parse(uri: String): Map<String, String>
```

解析 URI 为键值映射（含 `"scheme"`/`"userinfo"`/`"host"`/`"port"`/`"path"`/`"query"`/`"fragment"`），对应 Erlang `uri_string:parse/1`。

### `std_uri_string:recompose/1`

```cer
recompose(parts: Map<String, String>): String
```

从 URI 部件映射重组完整 URI，对应 Erlang `uri_string:recompose/1`。

### `std_uri_string:compose_query/1`

```cer
compose_query(params: Vec<{String, String}>): String
```

将 `{Key, Value}` 列表编码为查询字符串，对应 Erlang `uri_string:compose_query/1`。

### `std_uri_string:dissect_query/1`

```cer
dissect_query(query: String): Result<Vec<{String, String}>, String>
```

将查询字符串解析为 `{Key, Value}` 列表，对应 Erlang `uri_string:dissect_query/1`。


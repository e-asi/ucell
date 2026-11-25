# 模块 `std_http`

HTTP/1.x 请求与响应的解析、响应构造和分块解码。

## 导出函数

### `std_http:parse_head/1`

```cer
parse_head(data: Binary): Result<Json, String>
```

解析请求行与请求头。

### `std_http:parse_request/1`

```cer
parse_request(data: Binary): Result<Json, String>
```

解析完整 HTTP 请求。

### `std_http:parse_response_head/1`

```cer
parse_response_head(data: Binary): Result<Json, String>
```

解析响应状态行与响应头。

### `std_http:parse_response/1`

```cer
parse_response(data: Binary): Result<Json, String>
```

解析完整 HTTP 响应。

### `std_http:build_response/3`

```cer
build_response(status: u64, headers: Json, body: Binary): Result<Binary, String>
```

根据状态码、响应头和正文构造 HTTP 响应字节串。

### `std_http:header/2`

```cer
header(message: Json, name: String): Option<String>
```

从已解析的报文按名称读取头字段。

### `std_http:chunk_size/1`

```cer
chunk_size(line: Binary): Result<u64, String>
```

从分块长度行读取字节数。

### `std_http:decode_chunked/2`

```cer
decode_chunked(data: Binary, max_bytes: u64): Result<Binary, String>
```

解码分块正文，max_bytes 指定解码后的字节上限。


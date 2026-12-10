# 模块 `zlib`

仿 Erlang `zlib` 的压缩、解压与校验和模块（底层走受控 Rust 原生 ValueBuiltin + JIT 直调）。

## 导出函数

### `zlib:compress/1`

```cer
compress(data: Binary): Result<Binary, String>
```

RFC 1950 zlib 压缩（含头与 Adler-32 尾），对应 Erlang `zlib:compress/1`。

### `zlib:uncompress/1`

```cer
uncompress(data: Binary): Result<Binary, String>
```

RFC 1950 zlib 解压（校验 Adler-32 并受配置化的 codec 字节预算保护），对应 Erlang `zlib:uncompress/1`。

### `zlib:gzip/1`

```cer
gzip(data: Binary): Result<Binary, String>
```

RFC 1952 gzip 压缩，对应 Erlang `zlib:gzip/1`。

### `zlib:gunzip/1`

```cer
gunzip(data: Binary): Result<Binary, String>
```

RFC 1952 gunzip 解压（校验 CRC-32 与原始长度），对应 Erlang `zlib:gunzip/1`。

### `zlib:zip/1`

```cer
zip(data: Binary): Result<Binary, String>
```

RFC 1951 原始 DEFLATE 压缩，对应 Erlang `zlib:zip/1`。

### `zlib:unzip/1`

```cer
unzip(data: Binary): Result<Binary, String>
```

RFC 1951 原始 INFLATE 解压，对应 Erlang `zlib:unzip/1`。

### `zlib:crc32/1`

```cer
crc32(data: Binary): u64
```

计算 IEEE 802.3 CRC-32 校验和，对应 Erlang `zlib:crc32/1`。

### `zlib:adler32/1`

```cer
adler32(data: Binary): u64
```

计算 Adler-32 校验和，对应 Erlang `zlib:adler32/1`。


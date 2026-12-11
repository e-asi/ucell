# 模块 `filelib`

基于 fs 受控根目录的路径查询和目录准备。

## 导出函数

### `filelib:ensure_dir/1`

```cer
ensure_dir(path: String): Result<bool, String>
```

递归建立 path 的父目录，已存在时成功。

### `filelib:is_regular/1`

```cer
is_regular(path: String): Result<bool, String>
```

判断 path 是否指向普通文件。

### `filelib:is_dir/1`

```cer
is_dir(path: String): Result<bool, String>
```

判断 path 是否是目录。

### `filelib:wildcard/1`

```cer
wildcard(pattern: String): Result<Vec<String>, String>
```

用 / 分隔路径，支持 *、?、字符类和跨目录的 **。结果按名称排序。
点文件须显式匹配，跳过符号链接，遍历受 I/O 根目录和字节预算限制。

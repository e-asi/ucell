# 模块 `file`

有当前位置的二进制文件流。句柄属于当前运行域，关闭后失效。

## 导出类型

### `struct File`

```cer
struct File { handle: u64 }
```

打开文件的运行时标识。

## 导出函数

### `file:open/2`

```cer
open(path: String, mode: atom): Result<File, String>
```

在 I/O 根目录内以 read、write、append 或 read_write 模式打开普通文件。

### `file:read/2`

```cer
read(f: File, count: u64): Result<Option<Binary>, String>
```

读取至多 count 个字节。EOF 返回 None，零长度读取返回空 Binary。

### `file:read_line/1`

```cer
read_line(f: File): Result<Option<Binary>, String>
```

按字节读取一行，结果包含行尾 LF。

### `file:write/2`

```cer
write(f: File, bytes: Binary): Result<u64, String>
```

从当前位置写入全部数据，返回写入字节数。

### `file:position/2`

```cer
position(f: File, offset: u64): Result<u64, String>
```

将当前位置设置为从文件头计数的绝对字节偏移并返回新位置。

### `file:sync/1`

```cer
sync(f: File): Result<bool, String>
```

将文件数据和元数据同步到存储设备。

### `file:close/1`

```cer
close(f: File): Result<bool, String>
```

关闭文件句柄。重复关闭返回 Ok(false)。

### `file:list_dir/1`

```cer
list_dir(path: String): Result<Vec<String>, String>
```

按名称排序列出目录条目。

### `file:read_file_info/1`

```cer
read_file_info(path: String): Result<fs::FileInfo, String>
```

查询文件类型和字节大小。

### `file:make_dir/1`

```cer
make_dir(path: String): Result<bool, String>
```

创建单级目录。

### `file:del_dir/1`

```cer
del_dir(path: String): Result<bool, String>
```

删除空目录。

### `file:rename/2`

```cer
rename(path: String, destination: String): Result<bool, String>
```

在 I/O 根目录内重命名或移动条目。

### `file:delete/1`

```cer
delete(path: String): Result<bool, String>
```

删除指定文件。

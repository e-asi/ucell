# 模块 `dets`

Cel 磁盘 Set 表，每个对象为 Term 元组。同键替换，写操作事务提交。

## 导出类型

### `struct Table`

```cer
struct Table { handle: u64, keypos: u64 }
```

路径以 I/O 根目录为基准，keypos 是从 1 开始的主键字段。

## 导出函数

### `dets:open_file/2`

```cer
open_file(path: String, keypos: u64): Result<Table, String>
```

建立或重开磁盘 Set。已有文件的主键下标须与创建时一致。

### `dets:insert/2`

```cer
insert(table: Table, row: Term): Result<bool, String>
```

在同一事务插入或覆盖对象。对象必须是含主键位置的元组。

### `dets:lookup/2`

```cer
lookup(table: Table, key: Term): Result<Option<Term>, String>
```

读取主键对应的对象，未命中返回 None。自定义 atom 使用 lookup/3 显式允许。

### `dets:lookup/3`

```cer
lookup(table: Table, key: Term, allowed: Vec<atom>): Result<Option<Term>, String>
```

解码时额外允许调用者指定的 atom，避免从磁盘自动创建 atom。

### `dets:delete/2`

```cer
delete(table: Table, key: Term): Result<bool, String>
```

删除主键，返回是否删除了已有行。

### `dets:sync/1`

```cer
sync(table: Table): Result<bool, String>
```

等待此前提交持久化，底层错误以 Err 返回。

### `dets:close/1`

```cer
close(table: Table): Result<bool, String>
```

关闭文件。重复关闭返回 false。

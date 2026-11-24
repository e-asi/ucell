# 模块 `std_set`

无重复元素集合（Set）模块。

## 导出类型

### `struct Set<T>`

```cer
struct Set<T> { entries: Map<T, bool> }
```

基于有序 Map 实现的集合，支持 `i64`/`u64`/`bool`/`String`/`atom` 元素。

## 导出函数

### `std_set:new/0`

```cer
new<T>(): Set<T>
```

创建一个空集合。

### `std_set:size/1`

```cer
size<T>(set: Set<T>): u64
```

返回集合中的元素数量。

### `std_set:contains/2`

```cer
contains<T>(set: Set<T>, value: T): bool
```

判断元素是否存在于集合中。

### `std_set:insert/2`

```cer
insert<T>(set: Set<T>, value: T): Set<T>
```

向集合中插入元素（已存在则保持不变），返回更新后的集合。

### `std_set:remove/2`

```cer
remove<T>(set: Set<T>, value: T): Set<T>
```

从集合中移除指定元素，返回更新后的集合。


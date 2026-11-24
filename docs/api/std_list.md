# 模块 `std_list`

不可变单向链表模块，配合 `[a, b | tail]` 字面量与模式匹配使用。

## 导出类型

### `enum List<T>`

```cer
enum List<T> {
    Empty,
    Cons(Link<T>)
}
```

递归单向链表：`Empty` 为空表，`Cons` 为表头与尾部链接。

### `struct Link<T>`

```cer
struct Link<T> { head: T, tail: Heap<List<T>> }
```

链表节点，尾部通过 `Heap<List<T>>` 托管存储。

## 导出函数

### `std_list:new/0`

```cer
new<T>(): List<T>
```

创建一个空链表。

### `std_list:cons/2`

```cer
cons<T>(head: T, tail: List<T>): Result<List<T>, String>
```

在表头前追加一个元素，返回新链表。

### `std_list:uncons/1`

```cer
uncons<T>(list: List<T>): Result<Option<{T, List<T>}>, String>
```

拆分表头与剩余尾部，空表返回 `Ok(None)`。


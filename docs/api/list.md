# 模块 `list`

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

### `list:new/0`

```cer
new<T>(): List<T>
```

创建一个空链表。

### `list:cons/2`

```cer
cons<T>(head: T, tail: List<T>): Result<List<T>, String>
```

在表头前追加一个元素，返回新链表。

### `list:uncons/1`

```cer
uncons<T>(list: List<T>): Result<Option<{T, List<T>}>, String>
```

拆分表头与剩余尾部，空表返回 `Ok(None)`。

### `list:from_vec/1`

```cer
from_vec<T>(xs: Vec<T>): Result<List<T>, String>
```

从向量末尾向前构造链表，保留输入顺序。

### `list:to_vec/1`

```cer
to_vec<T>(xs: List<T>): Result<Vec<T>, String>
```

按链接顺序生成向量，传播堆节点读取错误。

### `list:foldl/3`

```cer
foldl<T, A>(f: Fn<T, A, A>, initial: A, xs: List<T>): Result<A, String>
```

从表头开始累加，保留空表的初值。

### `list:foldr/3`

```cer
foldr<T, A>(f: Fn<T, A, A>, initial: A, xs: List<T>): Result<A, String>
```

从尾部开始折叠，回调接收元素和累加值。

### `list:map/2`

```cer
map<T, U>(f: Fn<T, U>, xs: List<T>): Result<List<U>, String>
```

转换链表元素并按原顺序构造结果链表。

### `list:filter/2`

```cer
filter<T>(pred: Fn<T, bool>, xs: List<T>): Result<List<T>, String>
```

返回满足谓词的元素组成的链表。

# 模块 `std_queue`

双栈实现的先进先出（FIFO）队列模块。

## 导出类型

### `struct Queue<T>`

```cer
struct Queue<T> { incoming: Vec<T>, outgoing: Vec<T> }
```

基于入队/出队双向量实现的先进先出队列。

## 导出函数

### `std_queue:new/0`

```cer
new<T>(): Queue<T>
```

创建一个空队列。

### `std_queue:size/1`

```cer
size<T>(queue: Queue<T>): u64
```

返回队列当前的元素个数。

### `std_queue:push/2`

```cer
push<T>(queue: Queue<T>, value: T): Queue<T>
```

将元素压入队尾，返回更新后的队列。

### `std_queue:pop/1`

```cer
pop<T>(queue: Queue<T>): {Queue<T>, Option<T>}
```

弹出队首元素，返回 `{更新后的队列, Option<T>}`。


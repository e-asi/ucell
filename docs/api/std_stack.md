# 模块 `std_stack`

后进先出（LIFO）栈模块。

## 导出类型

### `struct Stack<T>`

```cer
struct Stack<T> { values: Vec<T> }
```

基于动态向量实现的后进先出栈。

## 导出函数

### `std_stack:new/0`

```cer
new<T>(): Stack<T>
```

创建一个空栈。

### `std_stack:size/1`

```cer
size<T>(stack: Stack<T>): u64
```

返回栈内当前元素个数。

### `std_stack:push/2`

```cer
push<T>(stack: Stack<T>, value: T): Stack<T>
```

将元素压入栈顶，返回更新后的栈。

### `std_stack:pop/1`

```cer
pop<T>(stack: Stack<T>): {Stack<T>, Option<T>}
```

弹出栈顶元素，返回 `{更新后的栈, Option<T>}`。


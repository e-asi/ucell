# 模块 `std_tree`

受托管堆承载的递归二叉树模块。

## 导出类型

### `enum Tree<T>`

```cer
enum Tree<T> {
    Empty,
    Node(Branch<T>)
}
```

递归二叉树：`Empty` 表示空树，`Node` 包含根节点与左右子树。

### `struct Branch<T>`

```cer
struct Branch<T> { value: T, left: Heap<Tree<T>>, right: Heap<Tree<T>> }
```

二叉树节点结构，左右子树通过 `Heap<Tree<T>>` 存储。

## 导出函数

### `std_tree:new/0`

```cer
new<T>(): Tree<T>
```

创建一棵空二叉树。

### `std_tree:node/3`

```cer
node<T>(value: T, left: Tree<T>, right: Tree<T>): Result<Tree<T>, String>
```

以给定值和左右子树构造新的二叉树节点。

### `std_tree:split/1`

```cer
split<T>(tree: Tree<T>): Result<Option<{T, Tree<T>, Tree<T>}>, String>
```

拆分二叉树，空树返回 `Ok(None)`，非空返回 `Ok(Some({根值, 左子树, 右子树}))`。

### `std_tree:size/1`

```cer
size<T>(tree: Tree<T>): Result<u64, String>
```

统计二叉树中的节点总数。


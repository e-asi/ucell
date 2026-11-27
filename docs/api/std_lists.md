# 模块 `std_lists`

仿 Erlang `lists` 的纯 `.cer` 序列操作模块（100% 走 Cranelift JIT）。

## 导出函数

### `std_lists:reverse/1`

```cer
reverse<T>(xs: Vec<T>): Vec<T>
```

反转序列，对应 Erlang `lists:reverse/1`。

### `std_lists:append/2`

```cer
append<T>(a: Vec<T>, b: Vec<T>): Vec<T>
```

拼接两个序列，对应 Erlang `lists:append/2`。

### `std_lists:concat/1`

```cer
concat<T>(xss: Vec<Vec<T>>): Vec<T>
```

展平一层嵌套序列，对应 Erlang `lists:concat/1` / `lists:append/1`。

### `std_lists:member/2`

```cer
member<T>(elem: T, xs: Vec<T>): bool
```

判断元素是否存在于序列中，对应 Erlang `lists:member/2`。

### `std_lists:nth/2`

```cer
nth<T>(n: u64, xs: Vec<T>): Option<T>
```

按 1 基下标读取元素，越界返回 `None`，对应 Erlang `lists:nth/2`。

### `std_lists:nthtail/2`

```cer
nthtail<T>(n: u64, xs: Vec<T>): Vec<T>
```

跳过前 `n` 个元素返回剩余尾部，对应 Erlang `lists:nthtail/2`。

### `std_lists:sublist/3`

```cer
sublist<T>(xs: Vec<T>, start: u64, count: u64): Vec<T>
```

从 1 基偏移 `start` 开始截取最多 `count` 个元素，对应 Erlang `lists:sublist/3`。

### `std_lists:last/1`

```cer
last<T>(xs: Vec<T>): Option<T>
```

返回最后一个元素，空序列返回 `None`，对应 Erlang `lists:last/1`。

### `std_lists:droplast/1`

```cer
droplast<T>(xs: Vec<T>): Vec<T>
```

去掉最后一个元素，对应 Erlang `lists:droplast/1`。

### `std_lists:duplicate/2`

```cer
duplicate<T>(n: u64, elem: T): Vec<T>
```

重复生成 `n` 个相同元素，对应 Erlang `lists:duplicate/2`。

### `std_lists:seq/2`

```cer
seq(from: i64, to: i64): Vec<i64>
```

生成闭区间 `[from, to]` 的递增整数序列，对应 Erlang `lists:seq/2`。

### `std_lists:seq_step/3`

```cer
seq_step(from: i64, to: i64, incr: i64): Vec<i64>
```

按步长 `incr` 生成整数序列，对应 Erlang `lists:seq/3`。

### `std_lists:sum/1`

```cer
sum(xs: Vec<i64>): i64
```

对整数序列求和，对应 Erlang `lists:sum/1`。

### `std_lists:max/1`

```cer
max<T>(xs: Vec<T>): Option<T>
```

返回序列中的最大值，空序列返回 `None`，对应 Erlang `lists:max/1`。

### `std_lists:min/1`

```cer
min<T>(xs: Vec<T>): Option<T>
```

返回序列中的最小值，空序列返回 `None`，对应 Erlang `lists:min/1`。

### `std_lists:delete/2`

```cer
delete<T>(elem: T, xs: Vec<T>): Vec<T>
```

删除首次出现的匹配元素，对应 Erlang `lists:delete/2`。

### `std_lists:zip/2`

```cer
zip<A, B>(a: Vec<A>, b: Vec<B>): Vec<{A, B}>
```

将两个等长序列压缩为二元组序列，对应 Erlang `lists:zip/2`。

### `std_lists:unzip/1`

```cer
unzip<A, B>(pairs: Vec<{A, B}>): {Vec<A>, Vec<B>}
```

将二元组序列拆分为两个序列，对应 Erlang `lists:unzip/1`。

### `std_lists:sort/1`

```cer
sort<T>(xs: Vec<T>): Vec<T>
```

升序排序（稳定插入排序），对应 Erlang `lists:sort/1`。

### `std_lists:usort/1`

```cer
usort<T>(xs: Vec<T>): Vec<T>
```

升序排序并去重，对应 Erlang `lists:usort/1`。

### `std_lists:uniq/1`

```cer
uniq<T>(xs: Vec<T>): Vec<T>
```

保持首次出现顺序去重，对应 Erlang `lists:uniq/1`。

### `std_lists:enumerate/1`

```cer
enumerate<T>(xs: Vec<T>): Vec<{u64, T}>
```

为每个元素附带 1 基序号，对应 Erlang `lists:enumerate/1`。

### `std_lists:join/2`

```cer
join<T>(sep: T, xs: Vec<T>): Vec<T>
```

在相邻元素之间插入分隔元素 `sep`，对应 Erlang `lists:join/2`。

### `std_lists:split/2`

```cer
split<T>(n: u64, xs: Vec<T>): {Vec<T>, Vec<T>}
```

在位置 `n` 切分序列为 `{前n个, 剩余}`，对应 Erlang `lists:split/2`。

### `std_lists:prefix/2`

```cer
prefix<T>(pref: Vec<T>, xs: Vec<T>): bool
```

判断 `pref` 是否为 `xs` 的前缀，对应 Erlang `lists:prefix/2`。

### `std_lists:suffix/2`

```cer
suffix<T>(suff: Vec<T>, xs: Vec<T>): bool
```

判断 `suff` 是否为 `xs` 的后缀，对应 Erlang `lists:suffix/2`。

### `std_lists:keyfind/2`

```cer
keyfind<K, V>(key: K, list: Vec<{K, V}>): Option<{K, V}>
```

按键查找二元组列表中首个匹配条目，对应 Erlang `lists:keyfind/3`（键在第 1 位）。

### `std_lists:keymember/2`

```cer
keymember<K, V>(key: K, list: Vec<{K, V}>): bool
```

判断按键是否存在于二元组列表中，对应 Erlang `lists:keymember/3`。

### `std_lists:keydelete/2`

```cer
keydelete<K, V>(key: K, list: Vec<{K, V}>): Vec<{K, V}>
```

删除二元组列表中首个匹配键的条目，对应 Erlang `lists:keydelete/3`。

### `std_lists:keyreplace/3`

```cer
keyreplace<K, V>(key: K, list: Vec<{K, V}>, replacement: {K, V}): Vec<{K, V}>
```

替换二元组列表中首个匹配键的条目，对应 Erlang `lists:keyreplace/4`。


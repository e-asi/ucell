# 模块 `std_pg`

仿 Erlang `pg`（Process Groups）的命名分组注册与广播成员管理模块（纯 `.cer`）。

## 导出类型

### `struct Scope<T>`

```cer
struct Scope<T> { groups: Map<String, Vec<T>> }
```

进程/服务分组作用域，按组名维护成员列表。

## 导出函数

### `std_pg:new/0`

```cer
new<T>(): Scope<T>
```

创建空分组作用域，对应 Erlang `pg:start/1` 的初始状态。

### `std_pg:join/3`

```cer
join<T>(scope: Scope<T>, group: String, member: T): Scope<T>
```

将成员加入指定分组（同一成员可重复加入或去重，此处保持去重），对应 Erlang `pg:join/3`。

### `std_pg:leave/3`

```cer
leave<T>(scope: Scope<T>, group: String, member: T): Scope<T>
```

将成员从指定分组移除，组为空时自动清理组键，对应 Erlang `pg:leave/3`。

### `std_pg:get_members/2`

```cer
get_members<T>(scope: Scope<T>, group: String): Vec<T>
```

查询指定分组的所有成员，对应 Erlang `pg:get_members/2`。

### `std_pg:which_groups/1`

```cer
which_groups<T>(scope: Scope<T>): Vec<String>
```

返回当前所有非空分组名，对应 Erlang `pg:which_groups/1`。

### `std_pg:member_count/2`

```cer
member_count<T>(scope: Scope<T>, group: String): u64
```

返回指定分组的成员数量。

### `std_pg:has_member/3`

```cer
has_member<T>(scope: Scope<T>, group: String, member: T): bool
```

判断成员是否在指定分组中。


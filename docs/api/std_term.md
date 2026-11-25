# 模块 `std_term`

动态通用值（类 `Any` / Erlang Term）模块，支持在同一容器中混装任意类型并接入 Tier 1 Cranelift JIT。

## 导出类型

### `enum Term`

```cer
enum Term {
    Nil,
    Bool(bool),
    Int(i64),
    UInt(u64),
    Float(f64),
    Atom(atom),
    Str(String),
    Bin(Binary),
    List(Vec<Heap<Term>>),
    Tuple(Vec<Heap<Term>>),
    Map(Map<atom, Heap<Term>>)
}
```

通用动态值枚举，递归容器通过 `Heap<Term>` 托管存储。

## 导出函数

### `std_term:nil/0`

```cer
nil(): Term
```

构造空值 `Term::Nil`。

### `std_term:bool/1`

```cer
bool(value: bool): Term
```

构造布尔动态值。

### `std_term:int/1`

```cer
int(value: i64): Term
```

构造 `i64` 整数动态值。

### `std_term:uint/1`

```cer
uint(value: u64): Term
```

构造 `u64` 无符号整数动态值。

### `std_term:float/1`

```cer
float(value: f64): Term
```

构造 `f64` 浮点动态值。

### `std_term:atom/1`

```cer
atom(value: atom): Term
```

构造原子动态值。

### `std_term:str/1`

```cer
str(value: String): Term
```

构造字符串动态值。

### `std_term:bin/1`

```cer
bin(value: Binary): Term
```

构造二进制字节动态值。

### `std_term:empty_list/0`

```cer
empty_list(): Term
```

构造空的动态列表 `Term::List`。

### `std_term:empty_tuple/0`

```cer
empty_tuple(): Term
```

构造空的动态元组 `Term::Tuple`。

### `std_term:empty_map/0`

```cer
empty_map(): Term
```

构造空的动态键值表 `Term::Map`。

### `std_term:box_term/1`

```cer
box_term(value: Term): Result<Heap<Term>, String>
```

将 `Term` 装箱为托管堆句柄 `Heap<Term>`。

### `std_term:unbox_term/1`

```cer
unbox_term(boxed: Heap<Term>): Result<Term, String>
```

将 `Heap<Term>` 解箱还原为 `Term`。

### `std_term:push/2`

```cer
push(term: Term, item: Term): Result<Term, String>
```

向 `Term::List` 末尾追加一个动态值。

### `std_term:tuple_push/2`

```cer
tuple_push(term: Term, item: Term): Result<Term, String>
```

向 `Term::Tuple` 末尾追加一个动态值。

### `std_term:at/2`

```cer
at(term: Term, index: u64): Result<Option<Term>, String>
```

按零基下标读取列表或元组，越界返回 Ok(None)，传入其他类型返回 Err。

### `std_term:size/1`

```cer
size(term: Term): Option<u64>
```

返回列表、元组或 Map 的元素数，标量返回 None。

### `std_term:put/3`

```cer
put(term: Term, key: atom, value: Term): Result<Term, String>
```

向 `Term::Map` 写入指定原子键对应的动态值。

### `std_term:get/2`

```cer
get(term: Term, key: atom): Result<Option<Term>, String>
```

按原子键从 `Term::Map` 读取并解箱动态值。

### `std_term:tag/1`

```cer
tag(term: Term): atom
```

返回动态值的运行时类型标签原子（如 `'int'`、`'str'`、`'map'`）。

### `std_term:is_nil/1`

```cer
is_nil(term: Term): bool
```

判断是否为 `Term::Nil`。

### `std_term:as_bool/1`

```cer
as_bool(term: Term): Option<bool>
```

若为 `Term::Bool` 则提取 `bool`，否则返回 `None`。

### `std_term:as_int/1`

```cer
as_int(term: Term): Option<i64>
```

若为 `Term::Int` 则提取 `i64`，否则返回 `None`。

### `std_term:as_uint/1`

```cer
as_uint(term: Term): Option<u64>
```

若为 `Term::UInt` 则提取 `u64`，否则返回 `None`。

### `std_term:as_float/1`

```cer
as_float(term: Term): Option<f64>
```

若为 `Term::Float` 则提取 `f64`，否则返回 `None`。

### `std_term:as_atom/1`

```cer
as_atom(term: Term): Option<atom>
```

若为 `Term::Atom` 则提取 `atom`，否则返回 `None`。

### `std_term:as_str/1`

```cer
as_str(term: Term): Option<String>
```

若为 `Term::Str` 则提取 `String`，否则返回 `None`。

### `std_term:as_bin/1`

```cer
as_bin(term: Term): Option<Binary>
```

若为 `Term::Bin` 则提取 `Binary`，否则返回 `None`。


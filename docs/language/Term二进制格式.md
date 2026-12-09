# Term 二进制格式 UCT v1

`std_term:term_to_binary(value)` 将一个 `std_term::Term` 序列化为 `Result<Binary, String>`。`std_term:binary_to_term(bytes)` 校验整个输入并返回 `Result<Term, String>`。UCT 是 cel 自有格式。与其他语言交换数据时，双方需要采用相同的格式版本。

`std_term:binary_to_term_with_atoms(bytes, allowed)` 接受额外的 `Vec<atom>`。默认允许 `'nil'`、`'true'`、`'false'`、`'ok'`、`'error'` 和 `'undefined'`。解码器只从已允许的 atom 中选取，遇到新名称返回 `Err`。这条规则同样适用于 Map 的键。编码时可写出任意已有 atom。

```cer
restore(): Result<std_term::Term, String> ->
    term = std_term:put(std_term:empty_map(), 'route', std_term:str("/health"))?,
    bytes = std_term:term_to_binary(term)?,
    allowed: Vec<atom> = vec:new(),
    vec:push(allowed, 'route'),
    std_term:binary_to_term_with_atoms(bytes, allowed).
```

### 布局

文件头是四个字节 `55 43 54 01`（十六进制），随后恰有一个根节点。每个节点从一个字节的标签开始。所有多字节整数均为小端序，有符号整数采用二进制补码。下表标签用十进制表示。

| 标签 | Term 变体 | 标签后的内容 |
| --- | --- | --- |
| 0 | Nil | 无 |
| 1 | Bool | 一个字节，0 或 1 |
| 2、3 | Int、UInt | 8 字节 i64、u64 |
| 4 | Float | 8 字节 IEEE 754 f64 位模式 |
| 5、6 | Atom、Str | 4 字节 u32 字节数，随后是 UTF-8 字节 |
| 7 | Bin | 4 字节 u32 字节数，随后是原始字节 |
| 8、9 | List、Tuple | 4 字节 u32 元素数，随后按索引递增保存子节点 |
| 10 | Map | 4 字节 u32 键值对数，随后按插入顺序交替保存 Atom 键节点与值节点 |
| 11、12 | I8、U8 | 1 字节 i8、u8 |
| 13、14 | I16、U16 | 2 字节 i16、u16 |
| 15、16 | I32、U32 | 4 字节 i32、u32 |
| 17、18 | I128、U128 | 16 字节 i128、u128 |
| 19 | F32 | 4 字节 IEEE 754 f32 位模式 |
| 20 | Char | 4 字节 u32，取值为 Unicode 标量 |

例如 `List([Nil, Bool(true)])` 编码为 `55 43 54 01 08 02 00 00 00 00 01 01`。浮点数保留符号零和 NaN 的位模式。整数宽度、List 和 Tuple、Atom 和 Str 均有独立的标签。

同样的整数值用不同类型构造时，编码的标签和长度都不同。

| 表达式 | 完整编码（十六进制） |
| --- | --- |
| `std_term:u8(1)` | `55 43 54 01 0C 01` |
| `std_term:uint(1)` | `55 43 54 01 03 01 00 00 00 00 00 00 00` |

### 限额和所有权

| 限额 | UCT v1 |
| --- | --- |
| 每个数据段长度及容器计数 | UCT v1 使用无符号 32 位长度或计数字段，输入还须满足实际值表示和运行资源约束 |
| 结点总数与嵌套深度 | 由结构验证、容器表示与执行资源约束共同决定 |
| 每个 atom 名称 | 最多 255 个 UTF-8 字节 |
| 额外允许的 atom | 调用提供允许列表。进程 atom 表和 Vec 本身仍受对应资源约束 |

解码遇到不支持的版本或标签、非法布尔或字符值、无效 UTF-8、非 atom 键、重复键、截断、尾随数据或超限时返回 `Err(String)`。读取不完整的网络帧时，调用方应先收齐帧再交给解码函数。

编码按值访问 `Heap<Term>` 子节点，重复引用按出现次数编码。输出仅含数据。解码在当前执行器中重新构造容器和子节点，所得值归调用方所有。Actor 可以把编码后的 Binary 存入共享表。结构较大时，编解码的临时节点和集合仍占用调用方的逻辑内存。[标准库 API](../api/std_term.md) · [UCT 编解码器](../../src/celc-mir/src/codecs/term_wire.rs)

例如，含 256 个 `UInt` 的 List 编码后为 2,313 字节，即 4 字节文件头、5 字节容器头和 256 个各 9 字节的子节点。实际解码内存还包括容器、堆值和临时结点。

### JIT 调用边界

Rust 宿主可指定 Cranelift JIT 直接调用 `binary_to_term`、`binary_to_term_with_atoms` 和 `term_to_binary`。解码返回的 `Term` 可以保存到调用结束后再使用，其嵌套子节点由 VM 堆值持有。后续 JIT 或 MIR 调用都可以接收这个值。向其他进程发送或写入持久存储时，使用 `term_to_binary` 生成 UCT 字节。

如果宿主只需要最终字节，可以在一个入口内完成往返，让中间的堆节点只占用本次 JIT 调用的局部存储。

```cer
roundtrip(bytes: Binary): Result<Binary, String> ->
    value = std_term:binary_to_term(bytes)?,
    std_term:term_to_binary(value).
```

### 类型与升级

UCT v1 给 21 个 Term 变体各分配一个标签。比如 `std_term:u8(1)` 和 `std_term:uint(1)` 解码后仍分别为 `U8(1)` 和 `UInt(1)`。调用带具体宽度的构造函数即可保留原类型。如果业务先显式转换为 u64 并构造 UInt，编码会保存转换后的值。

新增公开枚举分支后，对旧 Term 做穷尽匹配的源码需要覆盖新增分支或使用通配分支。UCT 按这里的标签读写，不依赖进程内句柄、枚举布局或目标机器的指针宽度。已有服务若持久化了旧版 Actor 状态或 `Heap<Term>` 的内部格式，应按原有状态模式和迁移规则升级；UCT 的兼容性只适用于使用公开接口写出的 UCT 数据。

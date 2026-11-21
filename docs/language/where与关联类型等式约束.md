# where 与关联类型等式约束

2026-11-16。在静态 trait、关联类型和多约束上补 `where` 与命名关联类型等式，继续普通 fn/on、request/receive 和隐式挂起。

## 语法

```rust
fn decode_record<C>(codec:C,text:String)->Result<Record,String>
where C:Decode<Item=Record>+CodecInfo,
      C::Item:Validate+Encode{
    return Ok(decode_request(codec,text)?);
}

struct Packet<C> where C:Decode<Item=Record>{value:C::Item}
enum Event<C> where C:Decode<Item=Record>{Value(Packet<C>)}
actor Store<C> where C:Decode<Item=Record>{ /* state/on ... */ }
impl<C> Decode for Strict<C> where C:Decode<Item=Record>{ /* type/method ... */ }
```

函数在参数和返回类型之后、struct/enum 在类型参数之后、Actor 在可选构造参数之后、impl 在目标类型之后写 where，后接声明体。多个谓词用逗号分隔，可留尾逗号；每条谓词的多个约束用 `+`。

支持类型参数谓词、`T::Item` 投影谓词，以及 `Vec<T>` 等受支持具体/聚合类型的谓词。impl 内也可写 `Self:OtherTrait`、`Self::Item:Integer`。Actor handler 和 impl 方法继承外层条件，当前不允许再添加独立方法 where 条件；后续已补 [trait 声明级 where/supertrait](trait级where与supertrait.md)。

类型参数的 where 谓词归一到已有 inline 约束，其他谓词保存为显式 AST。`T:A` 与 `where T:A<Item=u64>` 可合并；同一关联等式重复给出会报错。条件在普通类型、所有权、消息签名和 LLVM 布局之前证明，完成后移除已履行的条件。

## 关联类型等式

`Decode<Item=Record>` 要求所选实现的 Item 精确为 Record；支持多个命名等式和嵌套类型，例如 `Codec<Item=Vec<u64>,Error=String>`。等式也能用于关联类型声明的约束：

```rust
trait Outer{
    type Item;
    type Nested:Decode<Item=Self::Item>;
}
```

编译器核对 impl 的真实定义，不能用上下文结果类型覆盖实现。同字段、同布局的两个不同 struct 也不相等。未知关联名、未知 RHS 类型、等式冲突或未满足的 where 谓词会报错；签名及条件结构也检查未使用模板，泛型体和具体谓词在实例化时检查。

等式右侧可以引用其他泛型参数或已确定的关联投影。从已知属主选出关联类型后，可继续推断 RHS 参数，例如：

```rust
fn take<C,U>(codec:C)->C::Item
where C:Decode<Item=U>,U:Integer{ /* ... */ }
```

若 C 已从实参确定为 Item=u64 的解码器，则 U=u64。仍不根据某个 Item 反推 C，也不接受没有实参/返回类型或具体谓词依据的循环类型推断。复杂嵌套记录可显式给出类型实例帮助推断。等式不产生隐式转换、clone 或所有权豁免。

## 服务与 Shell

新增[五文件记录服务入口](../../examples/select-service/where_record_service.cer)，复用 typed_codec/json_record，新增 [record_contract](../../examples/select-service/protocol/record_contract.cer) 和 [record_gateway](../../examples/select-service/service/record_gateway.cer)。

Strict<C> 的泛型 impl 要求 `C:Decode<Item=Record>`；Gateway<C> 同时检查 Item 的校验/编码能力，保存 `Option<C::Item>` 并提供 Handle、Snapshot、Count、Clear。通过等式，Snapshot 可以声明为 `Option<Record>`，Count 可读取记录字段。错误 JSON、空名称、超额请求不会覆盖旧状态，清空后可以继续处理。

```powershell
target/debug/ucell.exe run-project examples/select-service where_record_service --json
target/debug/ucell.exe run-project examples/select-service where_record_service --json -- '{"name":"next","count":9}'
node examples/select-service/where-trait-check.cjs
```

同源码受管与 LLVM 原生段实际执行，无 MIR 回退。有限脚本从相同声明组合单源常驻服务，根为 `Gateway<JsonRecordCodec>`；serve 仍接收一个源文件。同步 [where_values.cer](../../examples/select-service/where_values.cer) 经 ucellc build 生成 exe 并执行断言。

闭包与泛型 Fn 继承可确定的约束，等式 RHS 引用的类型参数也随 helper 保留；匿名 helper 身份包含保留的 where 条件。Shell 模块 reload 后继续使用保存的值/回调，收紧约束使现有回调无法编译时拒绝替换并保留旧定义，存活布局保护仍有效。没有加入外部落盘会话或发布包装。

## 边界

每个 where 最多 32 个谓词，每个类型参数最多 8 个 trait 约束，每个 trait 绑定最多 32 个关联等式；规范化约束文本最多 8KiB，继续受类型深度、证明及具体化上限约束。结构重叠的 impl 仍拒绝，不用 where 条件提供特化或宣称两个实现互斥。

等式使用 trait 绑定形式，不提供 `where T=U` 或 `where T::Item=Record` 的独立类型等式语法。完全限定消歧、具体/链式投影、GAT、关联默认值、trait 自身泛型、dyn、独立方法泛型、自定义析构和独立编译/版本 ABI 仍待开发。supertrait 以[后续范围](trait级where与supertrait.md)为准。Heap 仍为有界数据节点编码，包含复制；原生热更新/Shell、Linux/跨机及完整 1.0 集中验收仍后续。

无性能基准和全量测试。[开发及定向验证记录](../工程记录/where与关联类型等式约束-2026-11-16.md)。

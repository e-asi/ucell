# trait 关联类型与多约束

2026-11-16。在静态 trait 上补关联类型、关联类型约束与 `+` 多约束；源码仍使用普通 fn/on、request/receive 和隐式挂起。

## 声明与使用

```rust
trait Validate{fn validate(value:Self)->bool;}
trait Encode{fn encode(value:Self)->String;}
trait Decode{
    type Item:Validate+Encode;
    fn decode(codec:Self,text:String)->Result<Self::Item,String>;
}
trait CodecInfo{fn name(codec:Self)->String;}

impl Decode for JsonRecordCodec{
    type Item=Record;
    fn decode(codec:Self,text:String)->Result<Self::Item,String>{ /* ... */ }
}
fn read<C:Decode+CodecInfo>(codec:C,text:String)->Result<C::Item,String>{
    return Decode::decode(codec,text);
}
```

`type Item;` 声明关联类型，`impl` 必须给出 `type Item=...;`，可选约束写在 trait 声明上，例如 `type Item:Validate+Encode;`。支持只有关联类型的 trait；缺失、多余、重复或循环定义会报错。关联类型也可引用同一实现中的 `Self::Other`，或泛型实现参数上的 `T::Item`。泛型关联类型定义和关联类型默认值尚未开放。

函数、struct、enum、Actor 和泛型 impl 都能声明 `T:A+B`，也可组合内建约束，例如 `T:Integer+Display`。约束逐项检查，不因调用只用到一个方法而略过其他约束。每组最多 8 项，重复、未知约束会报错。多文件链接逐项解析模块路径，包括枚举的泛型约束。

`Self::Item` 在 trait/impl 中指当前 trait 的关联类型；泛型声明中的 `T::Item` 必须由 T 的约束唯一确定。两个约束同时声明 Item 时，该投影有歧义，当前拒绝使用；仍可同时声明这两个约束并使用不含歧义的其他成员。暂未提供完全限定的关联类型消歧语法、具体类型的 `Record::Item` 或 `T::Item::Other` 链式投影。

## 类型、所有权与挂起

关联类型在编译时解析，进入现有具体布局、所有权、消息签名和 LLVM 链路。支持在 `Option/Result/Vec/Map/Fn/Shared/Heap` 等既有类型中组合，具体结果仍受各类型的布局和能力规则约束；例如 Heap 数据规则会在展开关联类型后拒绝隐藏 Shared/Fn/ActorRef。

投影本身不能反推出属主。`fn read<T:Decode>(codec:T)->T::Item` 可从 codec 确定 T；只提供某个 Item 的值不能唯一确定 T。上下文结果类型会约束投影，但最终必须与选中的 impl 一致，不能覆盖实现定义。整数字面量仍需足够类型上下文，不根据某个用户 trait 的实现反向猜测有符号或无符号类型。

默认方法、闭包捕获和泛型函数值可使用关联类型；构造回调时仍需确定其泛型属主。方法内部的等待、`?`、request/receive 使用已有隐式挂起推断。关联类型约束在具体实现上验证，泛型实现于实例化时验证；递归关联别名及无依据的循环 impl 证明拒绝，有明确实现的递归关联约束可收敛。

每 trait 至多 32 个关联类型。关联解析沿用 16 层类型深度，并有 64 层活动解析上限；既有 trait/impl/具体化和运行预算保持。泛型方法体仍在实例化后进行普通检查。

## .cer 服务

四文件示例：

- [typed_codec.cer](../../examples/select-service/protocol/typed_codec.cer)：Decode 的 Item 必须同时满足 Validate 和 Encode；含默认检查方法、多约束函数和关联载荷枚举。
- [json_record.cer](../../examples/select-service/protocol/json_record.cer)：JSON 解码器的 Item=Record，验证名称和数量限制，编码返回 JSON。
- [typed_records.cer](../../examples/select-service/service/typed_records.cer)：`Records<C:Decode+CodecInfo>` 状态保存 `Option<C::Item>`；Handle、Snapshot、Json、Clear，错误输入保留原记录。
- [typed_record_service.cer](../../examples/select-service/typed_record_service.cer)：启动参数、配置及 request/receive 入口。

```powershell
target/debug/ucell.exe run-project examples/select-service typed_record_service --json
target/debug/ucell.exe run-project examples/select-service typed_record_service --json -- '{"name":"next","count":9}'
node examples/select-service/associated-trait-check.cjs
```

检查脚本还从同一份模块声明生成单源常驻入口，再用 `serve --actor "Records<JsonRecordCodec>"` 检查连续请求。当前 serve 本身仍接收一个源文件；本批没有新增 serve-project 或发布包装。

受管与 LLVM 原生段使用同源码，usage 中 executions>0、fallback=false。同步 [associated_values.cer](../../examples/select-service/associated_values.cer) 通过 `ucellc build` 构建 exe 并执行断言。Shell 保存关联类型的具体值和闭包，模块 reload 后仍可使用；影响存活数据布局的 impl 替换被拒绝，最后相关绑定释放后可替换。

## 后续边界

后续已补 [where 与关联类型等式约束](where与关联类型等式约束.md)，如 `Decode<Item=Record>` 和 `where C::Item:Validate`，并补 [trait 级 where 与 supertrait](trait级where与supertrait.md)。仍为封闭编译范围内的静态 trait：dyn 对象、trait 自身泛型、GAT、独立方法泛型、自定义析构 hook 及独立编译/跨版本 ABI 后续推进。Heap 的节点编码与复制边界不变。完整 1.0、原生热更新/Shell 和集中平台验收仍未完成。

本批不跑性能基准或全量测试。[开发与定向验证记录](../工程记录/trait关联类型与多约束-2026-11-16.md)。

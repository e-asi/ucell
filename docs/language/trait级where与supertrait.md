# trait 级 where 与 supertrait

2026-11-16。静态 trait 支持父接口和声明级条件，继续普通 fn/on、request/receive 与隐式挂起。

## 声明与实现

```rust
trait RecordSource:Decode<Item=Record>{}
trait AuditedSource:Decode<Item=Record>+CodecInfo{}
trait ServiceCodec:RecordSource+AuditedSource
where Self::Item:Validate+Encode{
    fn read(codec:Self,text:String)->Result<Self::Item,String>{
        return ServiceCodec::checked(codec,text);
    }
}
impl RecordSource for JsonRecordCodec{}
impl AuditedSource for JsonRecordCodec{}
impl ServiceCodec for JsonRecordCodec{}
```

`trait Child:ParentA+ParentB` 声明 supertrait。`where Self:Parent` 归一为同一类父接口条件；其他 where 谓词保留为声明契约，支持 `Self::Item:Validate`、聚合类型约束及命名关联等式。只有父接口/条件的 trait 可以不声明方法或关联类型。

每个子接口需要自己的 impl，父接口也需要独立 impl。实现子接口时不能把父方法或父关联定义重复塞进子 impl，编译器不会自动合并这些实现。具体 impl 定义时检查条件；泛型 impl 在实例化、调用或实际存储类型需要证明时检查。

`C:ServiceCodec` 会检查完整的父接口、关联等式和 trait 级 where。通过此约束，C 可使用继承的 `C::Item`；缺失父 impl、错误 Item、未满足的谓词和无依据的循环前提会拒绝。`Integer/Scalar/Bool` 也可作为数值类前提，不提供成员。

## 继承成员和菱形结构

`ServiceCodec::decode`、`ServiceCodec::checked`、`ServiceCodec::name` 可查找父接口成员，生成的调用仍指向成员声明者的具体实现。调用子接口限定的方法会先证明子接口契约；仅实现父接口的类型不能借子接口名字跳过条件。

继承图按原声明去重。上例的两条路径最终到同一个 Decode，Item 和 checked 只算一个成员。来自不同父声明的同名方法有歧义时，使用 `ParentA::method` 或 `ParentB::method` 明确选择。当前接口自己声明的方法优先；此规则同样应用于每条继承分支，不替换另一个 trait 的实现，也不引入运行时虚调用。

继承的同名关联类型按原声明去重；来自不同原声明的同名 Item 在 `T::Item` 中有歧义。当前不允许子 trait 重新声明继承的关联名。完全限定关联投影仍待开发，不能通过搜索顺序随意选一个类型。

父接口不存在、直接/间接循环继承及重复父约束在声明检查阶段拒绝。父 impl 通过 blanket 条件反过来依赖正在证明的子接口，也会被循环前提检查拒绝；这与已有、具有明确实现的递归数据关联契约分开处理。

## 泛型、闭包与工具链

支持 `impl<T:Parent> Child for T` 的泛型实现、泛型名义类型上的父实现、默认方法的继承类型结果及闭包。不同 impl 使用不同参数名时仍保留原成员来源。继承 `Self::Item` 的方法签名需要能从类型参数或结构匹配的父实现确定；仅在未来具体参数下才能从多个具体父实现中选择的投影，当前需给出可确定的签名或约束，不提供通用延迟限定投影。

多文件链接保留父接口与 where 元数据，并允许父方法通过子接口限定名进入编译器分派。Shell 保存 trait、impl 和回调的类型来源；父实现兼容更新后回调可继续使用，收紧 trait 条件而破坏存活程序时拒绝替换并保持旧定义。匿名默认回调的挂起和所有权仍走现有 Fn/帧链路。

接口图最多 64 个 trait，单个父约束组最多 8 项，静态继承遍历深度上限 32，并继续受已有具体证明、关联解析及具体化活动预算约束。没有引入新的运行预算或运行时 trait 类型擦除。

## .cer 服务

五文件[记录服务入口](../../examples/select-service/inherited_record_service.cer)复用 typed_codec/json_record，新增 [service_codec.cer](../../examples/select-service/protocol/service_codec.cer) 和 [inherited_gateway.cer](../../examples/select-service/service/inherited_gateway.cer)。

ServiceCodec 组合两个共享 Decode 的父接口，以 trait where 要求 Item 的校验/编码能力。Traced<C> 提供泛型适配，Actor 只写 `C:ServiceCodec`，即可保存 `Option<C::Item>`、处理 JSON 并提供 Snapshot/Count/Clear。错误请求保留旧状态，清空后继续服务。

```powershell
target/debug/ucell.exe run-project examples/select-service inherited_record_service --json
target/debug/ucell.exe run-project examples/select-service inherited_record_service --json -- '{"name":"next","count":9}'
node examples/select-service/super-trait-check.cjs
```

有限脚本检查同源码受管/LLVM 原生段、常驻泛型根、Shell 的继承默认回调和嵌套捕获、模块 reload、类型化快照及错误载荷的启动前拒绝。常驻服务从相同模块声明组合单源，以 `InheritedGateway<JsonRecordCodec>` 为根；serve 仍接收单源。同步 [super_values.cer](../../examples/select-service/super_values.cer) 经 ucellc build 生成 exe 并执行菱形继承/默认方法断言。

## 后续边界

当前为封闭程序内的静态分派。dyn、trait 自身泛型、GAT、完全限定关联投影、独立方法泛型/条件、关联默认值、自定义析构及独立泛型/跨版本 ABI 尚未开发。Heap 的有界数据编码与复制成本不变。原生热更新/Shell、Linux/跨机与完整 1.0 集中验收仍后续。

无性能基准或全量测试。[开发及定向验证记录](../工程记录/trait级where与supertrait-2026-11-16.md)。

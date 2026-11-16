# 闭包捕获、泛型函数值与 Shell 会话内保留

2026-11-16。在现有 Fn/fn_ref 和挂起推导式上，补齐显式按值捕获、泛型实例与连续 Shell 命令。源码继续普通 fn/on、request/receive 和隐式挂起。

## 显式捕获

```cer
fn render(prefix:String,n:u64)->String{
    std::time::sleep_ms(0);
    return str_concat(prefix,std::json::stringify(std::json::unsigned(n)));
}
fn factory(prefix:String)->Fn<u64,String>{
    return fn_ref(render,prefix);
}
fn main()->String{
    let callback:Fn<u64,String>=factory("saved:");
    let first:String=callback(7);
    return str_concat(first,callback(8));
}
```

`fn_ref(function,capture0,capture1,...)` 保存目标函数前若干个参数，得到只接收剩余参数的闭包。目标参数全部捕获后可获得零参数函数值。捕获表达式按源码顺序计算一次，创建者返回后环境继续有效，可保存到 Actor 状态、结构体、集合或返回给调用方。

捕获是独立的值快照：Owned 值在创建时移动进环境，需要继续使用原变量时写 `clone(value)`。调用读取闭包环境，每次给目标传入捕获值的副本，所以回调可重复调用并挂起；目标内部变更捕获参数不会改写闭包内的原快照。将含 Owned 环境的函数值传给其他普通函数仍遵守移动规则，调用方需要复用时显式 clone。捕获类型、实参数量、借用和源变量的已移动状态继续检查。

这是具名函数加显式捕获的闭包接口；后续已补[匿名函数语法与服务内 Shared cell 可变捕获](匿名函数与共享可变捕获.md)。函数值仍按具体签名生成类型分派，环境为编译器管理的值记录，沿用已有生命周期、取消、预算和 LLVM 检查点恢复。

## 泛型函数值

```cer
fn identity<T>(value:T)->T{std::time::sleep_ms(0);return value;}
fn apply<T>(callback:Fn<T,T>,value:T)->T{return callback(value);}
fn main()->u64{
    let callback:Fn<u64,u64>=fn_ref(identity);
    return apply(callback,7)+apply(fn_ref(identity),8);
}
```

泛型目标依据具体 Fn 上下文与捕获参数实例化；泛型函数参数、返回值及局部声明可以包含 `Fn<T,...>`。每个运行时函数值的类型已具体化，原有 Integer/Scalar/Bool 约束仍检查。无法从捕获或上下文确定类型时，需要声明具体 Fn；不推迟到运行时猜测类型。

Actor 操作先提供实际签名，再做泛型/函数值转换，确保泛型处理链与 request/receive 共存。`?` 的泛型结果提示保留 Option/Result 外层，只约束成功载荷，避免把 `Vec<Json>` 错当成 `Result<Vec<Json>,String>`。

## Shell 会话内保留

启动 `ucell shell --json` 后，分别提交：

```cer
fn render(prefix:String,n:u64)->String{std::time::sleep_ms(0);return str_concat(prefix,std::json::stringify(std::json::unsigned(n)));}
let callback:Fn<u64,String>=fn_ref(render,"saved:");
callback(7)
callback(8)
```

后两次分别得到 `saved:7`、`saved:8`。无需写 async/await。会话保留函数身份、具体签名和实际捕获值，后续命令直接使用，不重新执行创建表达式；嵌套在结构体/Vec 等容器中的函数值同样保留。可以先声明 Fn 字段或空函数值集合，再创建实际引用。

- 同签名函数重定义或模块 reload 成功后，已有引用调用新实现，捕获值保持原快照；泛型引用按原具体类型重新实例化。
- 新增同签名目标时，按目标身份调整已有函数值的内部标签，包含嵌套容器；不依赖旧枚举序号。
- 不兼容签名/捕获类型、编译失败或执行故障不发布本次绑定和回调元数据，原会话继续可用。已发生的 print 等外部副作用不回滚；业务 Err/None 仍是正常结果。
- `:drop` 释放对应绑定，`:reset` 清理整个会话；未被保留值引用的回调元数据随之移除。`--check` 保留符号类型，不执行捕获表达式。显示函数值时仅报告 `<function>`，不展示内部标签或环境内容。

所有数据仅在当前 Shell 进程内存中存活，关闭后清空。本批没有磁盘保存、崩溃恢复或原生 Shell 后端；Actor 服务仍用 run/serve 和 request/receive。

## 边界与可运行服务

继续遵守 128 个具体签名、每签名 64 个目标、最多 256 个目标配方，以及既有分段、字段、静态挂起和 256 字节名义续延布局边界。环境不允许借用跨挂起，也不新增递归名义类型，因此捕获函数值形成类型递归环时会明确拒绝。Shell cell/共享内存后端、泛型 Shared<T>、FnMut/FnOnce、运行时任意代码加载、跨独立版本函数值 ABI 和热更新/跨节点兼容仍待开发或验收。select 任务便利形式的泛型分支仍需具体包装函数。

```powershell
cargo build -p ucell -p ucellc --locked --offline
target/debug/ucell.exe run-project examples/select-service closures --json
node examples/select-service/closures-check.cjs
```

[BatchStore](../examples/select-service/service/batch.cer) 将导入的编码函数与配置字符串组合为状态中的闭包，JSON 批量解析通过泛型 Fn 参数执行；[入口](../examples/select-service/closures.cer)用 request/receive 配置、提交、导出，再调用泛型函数值。受管/原生返回相同的 `item:7item:{"ok":true}`；Shell 脚本另做十次连续提交。[开发记录](../工程记录/闭包捕获泛型函数值与Shell会话-2026-11-16.md)。本批没有跑性能基准或全量测试。

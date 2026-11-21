# case 分支挂起与泛型函数

`case` 的输入和被选中的分支都可包含挂起调用。输入只求值一次。模式绑定在分支局部作用域中，可在该分支的等待点之后继续使用。

```cer
fn echo<T>(value: T) -> T begin
    std::time::sleep_ms(1);
    value
end

fn choose<T>(value: Option<T>, fallback: T) -> T begin
    case value of
        Some(item) -> echo(item);
        None -> echo(fallback)
    end
end

main() -> i64 begin
    value: Option<i64> = Some(42);
    print_i64(choose(value, 0));
    0
end
```

编译器从调用的实参、返回类型上下文和声明约束推导具体类型，复用同一签名的实例。泛型 helper 可从普通函数、Actor Handler 或 Shell 调用。参与实例化的类型仍满足普通所有权约束，例如继续使用拥有型实参需显式 clone。挂起时，分支继续受可恢复帧布局和运行预算检查。Actor 类型参数及约束见[泛型类型与 Actor](泛型类型与Actor.md)。

[语言参考](语言参考.md) · [运行示例](../../examples/async-match-generic/README.md) · [历史实现记录](../工程记录/match泛型与整组热发布-2026-11-15.md)

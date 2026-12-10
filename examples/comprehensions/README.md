# Erlang 风格推导式开发示例

```cer
main(): u64 ->
    values = [1, 2, 3, 4],
    selected = [x * 2 || x <- values, x > 2],
    lookup: Map<i64, String> = #{x => "item" || x <- values},
    edited = #{key => str_concat(value, "!") || key := value <- lookup},
    bytes = <<byte + 1 || <<byte>> <= <<0, 1, 2>>, byte < 255>>,
    len(selected) + len(edited) + len(bytes).
```

列表推导返回 Vec，Map 推导返回 Map，二进制推导返回 Binary。限定条件从左到右执行，多个生成器依次嵌套，过滤条件必须是 bool；零生成器时过滤全真输出一次。每次进入生成器保留来源快照，绑定只在当前推导中可见。

Map 键支持 `i64`、`u64`、`bool`、`String` 和 `atom`，值可为 Owned 类型。重复键后写覆盖前值，保留原插入位置。删除后再插入会排到末尾。Binary 按完整字节存储，支持字面量、`binary_new`、`binary_push`、`len` 和受检下标。[语言参考](../../docs/language/语言参考.md)

生成器支持单名字、`_`、Map 双名字和单字节 Binary 模式。

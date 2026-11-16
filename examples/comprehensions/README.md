# Erlang 风格推导式开发示例

```cer
let selected=[x*2 || x <- values, x>2];
let lookup:Map<i64,String>=#{x => "item" || x <- values};
let edited=#{key => str_concat(value,"!") || key := value <- lookup};
let bytes=<<byte+1 || <<byte>> <= <<0,1,2>>, byte<255>>;
```

列表推导返回 Vec，Map 推导返回 Map，二进制推导返回 Binary。限定条件从左到右执行，多个生成器依次嵌套，过滤条件必须是 bool；零生成器时过滤全真输出一次。每次进入生成器保留来源快照，绑定只在当前推导中可见。

Map 键首版支持 i64/u64/bool/String，值可为 Owned 类型。重复键后写覆盖前值，保留原插入位置；提供 map_new/map_put/map_get/map_has 和 len。Binary 首版为完整字节，0..255，支持字面量、binary_new/binary_push、len 和受检下标。

本批没有完整 Erlang 位语法、模式筛选生成器、strict/zip 生成器；现有语法以单名字、`_`、Map 双名字和单字节 Binary 生成器为范围。Map 使用线性查找和快照缓冲，尚未优化为哈希表。示例尚未运行，按当前安排先开发、后集中调试。

# 集合快照遍历开发示例

`for item in iterable { ... }` 支持固定数组、快照切片与 Vec。进入时只求值一次 iterable 并保留其值快照，循环中的元素、长度不受原集合后续修改影响。每轮 item 也是按值快照；Owned 元素可以独立修改或消费，来源集合仍可使用。

本例包含循环中追加原 Vec、Owned 记录元素修改、嵌套循环、continue/break、切片、scalar 泛型和 `_` 丢弃绑定。循环变量仅在循环体可见，不可遮蔽已存在的局部变量。String 字符遍历、数字范围和 Actor/async for 尚未开放。

本批以源码开发为主，示例尚未运行；仅做必要 Cargo 编译衔接。

# 模块 `std_config`

配置文本解析、合并和按键读取。

## 导出函数

### `std_config:parse/1`

```cer
parse(text: String): Result<Json, String>
```

将配置文本解析为 Json 对象。

### `std_config:merge/2`

```cer
merge(base: Json, overlay: Json): Result<Json, String>
```

合并两个配置对象，overlay 中的值优先。

### `std_config:get/2`

```cer
get(config: Json, path: String): Option<Json>
```

按路径查找配置项，缺失时返回 None。

### `std_config:string/3`

```cer
string(config: Json, path: String, fallback: String): String
```

将标量配置读取为文本，缺失或无法转换时返回默认值。

### `std_config:integer/3`

```cer
integer(config: Json, path: String, fallback: i64): Result<i64, String>
```

读取整数，缺失时返回默认值，转换失败返回 Err。

### `std_config:boolean/3`

```cer
boolean(config: Json, path: String, fallback: bool): Result<bool, String>
```

读取布尔值，缺失时返回默认值，转换失败返回 Err。

### `std_config:required/2`

```cer
required(config: Json, path: String): Result<String, String>
```

读取必填字符串，缺失或类型错误时返回 Err。

### `std_config:keys/1`

```cer
keys(config: Json): Result<Vec<String>, String>
```

返回配置对象的顶层键。

### `std_config:set/3`

```cer
set(config: Json, key: String, value: String): Result<Json, String>
```

设置字符串配置项，返回更新后的对象。


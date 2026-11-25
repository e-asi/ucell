# 模块 `std_json`

JSON 解析、构造、访问与序列化模块。

## 导出函数

### `std_json:parse/1`

```cer
parse(text: String): Result<Json, String>
```

将 JSON 文本解析为 `Json` 值。

### `std_json:stringify/1`

```cer
stringify(value: Json): String
```

将 `Json` 值序列化为紧凑 JSON 字符串。

### `std_json:null/0`

```cer
null(): Json
```

构造 JSON `null`。

### `std_json:bool/1`

```cer
bool(value: bool): Json
```

构造 JSON 布尔值。

### `std_json:int/1`

```cer
int(value: i64): Json
```

构造 JSON 有符号整数值。

### `std_json:uint/1`

```cer
uint(value: u64): Json
```

构造 JSON 无符号整数值。

### `std_json:str/1`

```cer
str(value: String): Json
```

构造 JSON 字符串值。

### `std_json:array/1`

```cer
array(items: Vec<Json>): Json
```

从 `Vec<Json>` 构造 JSON 数组。

### `std_json:object/1`

```cer
object(entries: Map<String, Json>): Json
```

从 `Map<String, Json>` 构造 JSON 对象。

### `std_json:get/2`

```cer
get(obj: Json, key: String): Option<Json>
```

按键读取 JSON 对象字段，不存在或非对象返回 `None`。

### `std_json:at/2`

```cer
at(arr: Json, index: u64): Option<Json>
```

按零基下标读取 JSON 数组元素，越界或非数组返回 `None`。

### `std_json:as_str/1`

```cer
as_str(value: Json): Option<String>
```

若为 JSON 字符串则提取 `String`，否则返回 `None`。

### `std_json:as_i64/1`

```cer
as_i64(value: Json): Option<i64>
```

若为 JSON 整数且可表示则提取 `i64`，否则返回 `None`。

### `std_json:as_u64/1`

```cer
as_u64(value: Json): Option<u64>
```

若为 JSON 非负整数则提取 `u64`，否则返回 `None`。

### `std_json:as_bool/1`

```cer
as_bool(value: Json): Option<bool>
```

若为 JSON 布尔值则提取 `bool`，否则返回 `None`。

### `std_json:is_null/1`

```cer
is_null(value: Json): bool
```

判断是否为 JSON `null`。

### `std_json:size/1`

```cer
size(value: Json): Option<u64>
```

返回 JSON 数组或对象的元素数量，其他类型返回 `None`。

### `std_json:float64/1`

```cer
float64(value: f64): Result<Json, String>
```

构造有限浮点数，NaN 和无穷大返回 Err。

### `std_json:as_f64/1`

```cer
as_f64(value: Json): Option<f64>
```

把 JSON 数字转换为有限 f64，可能按浮点精度舍入。

### `std_json:keys/1`

```cer
keys(value: Json): Option<Vec<String>>
```

返回按字典序排列的对象键，其他类型返回 None。


# 模块 `std_re`

仿 Erlang `re` 的线性时间正则表达式模块（Thompson NFA，免疫 ReDoS）。

## 导出函数

### `std_re:run/2`

```cer
run(subject: String, pattern: String): Result<Option<{u64, u64}>, String>
```

查找首次匹配的 `{字节偏移, 字节长度}`，未匹配返回 `Ok(None)`，对应 Erlang `re:run/2`。

### `std_re:is_match/2`

```cer
is_match(subject: String, pattern: String): Result<bool, String>
```

判断字符串是否匹配正则。

### `std_re:find_all/2`

```cer
find_all(subject: String, pattern: String): Result<Vec<String>, String>
```

返回所有不重叠匹配的子串。

### `std_re:replace/3`

```cer
replace(subject: String, pattern: String, replacement: String): Result<String, String>
```

替换首次匹配的子串，对应 Erlang `re:replace/3`。

### `std_re:replace_all/3`

```cer
replace_all(subject: String, pattern: String, replacement: String): Result<String, String>
```

全局替换所有匹配子串，对应 Erlang `re:replace/4`（`global`）。

### `std_re:split/2`

```cer
split(subject: String, pattern: String): Result<Vec<String>, String>
```

按正则切分字符串，对应 Erlang `re:split/2`。


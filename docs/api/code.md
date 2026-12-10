# 模块 `code`

Per-VM module discovery and versioned loading.

## 导出函数

### `code:add_patha/1`

```cer
add_patha(directory: String): Result<bool, String>
```

### `code:add_pathz/1`

```cer
add_pathz(directory: String): Result<bool, String>
```

### `code:del_path/1`

```cer
del_path(directory: String): Result<bool, String>
```

### `code:get_path/0`

```cer
get_path(): Result<Vec<String>, String>
```

### `code:which/1`

```cer
which(module_name: String): Result<String, String>
```

### `code:is_loaded/1`

```cer
is_loaded(module_name: String): Result<bool, String>
```

### `code:all_loaded/0`

```cer
all_loaded(): Result<Vec<String>, String>
```

### `code:ensure_loaded/1`

```cer
ensure_loaded(module_name: String): Result<String, String>
```

### `code:load_file/1`

```cer
load_file(module_name: String): Result<String, String>
```

### `code:apply/3`

```cer
apply(module_name: atom, function_name: atom, arguments: Vec<Term>): Result<Term, String>
```

### `code:function_exported/3`

```cer
function_exported(module_name: String, function_name: String, arity: u64): Result<bool, String>
```

### `code:exports/1`

```cer
exports(module_name: String): Result<Vec<String>, String>
```

### `code:load_source/2`

```cer
load_source(module_name: String, source: String): Result<String, String>
```

### `code:soft_purge/1`

```cer
soft_purge(module_name: String): Result<bool, String>
```

### `code:eval/1`

```cer
eval(source: String): Result<String, String>
```


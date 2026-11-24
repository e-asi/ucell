# 模块 `std_bigint`

任意精度十进制有符号大整数模块（低位在前的十进制数位数组表示）。

## 导出类型

### `struct BigInt`

```cer
struct BigInt { negative: bool, digits: Vec<u64> }
```

任意精度十进制大整数。零值满足 `digits` 为空且 `negative` 为 `false`。

## 导出函数

### `std_bigint:from_u64/1`

```cer
from_u64(value: u64): BigInt
```

从无符号 64 位整数构造 `BigInt`。

### `std_bigint:parse/1`

```cer
parse(text: String): Result<BigInt, String>
```

解析可选 `+`/`-` 号的十进制整数字符串。

### `std_bigint:format/1`

```cer
format(value: BigInt): Result<String, String>
```

将 `BigInt` 格式化为十进制字符串。

### `std_bigint:compare/2`

```cer
compare(left: BigInt, right: BigInt): i64
```

比较两个 `BigInt`，返回 `-1`（小于）、`0`（相等）或 `1`（大于）。

### `std_bigint:add/2`

```cer
add(left: BigInt, right: BigInt): BigInt
```

计算两个 `BigInt` 之和。

### `std_bigint:subtract/2`

```cer
subtract(left: BigInt, right: BigInt): BigInt
```

计算 `left - right`。

### `std_bigint:multiply/2`

```cer
multiply(left: BigInt, right: BigInt): BigInt
```

计算两个 `BigInt` 之积。

### `std_bigint:shift_decimal/2`

```cer
shift_decimal(value: BigInt, places: u64): BigInt
```

十进制左移 `places` 位（等价于乘以 `10^places`）。

### `std_bigint:divmod/2`

```cer
divmod(numerator: BigInt, denominator: BigInt): Result<{BigInt, BigInt}, String>
```

带余除法，返回 `Ok({商, 余数})`（商朝零截断，除数为零返回 `Err`）。


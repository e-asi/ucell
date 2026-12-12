# 模块 `math`

通用数学函数模块（支持 `i8`～`i128` / `u8`～`u128` 泛型整数与浮点极值）。

## 导出函数

### `math:abs/1`

```cer
abs<T: Integer>(x: T): T
```

返回整数的绝对值。

### `math:abs_f32/1`

```cer
abs_f32(x: f32): f32
```

返回 `f32` 浮点数的绝对值。

### `math:abs_f64/1`

```cer
abs_f64(x: f64): f64
```

返回 `f64` 浮点数的绝对值。

### `math:min/2`

```cer
min<T>(a: T, b: T): T
```

返回两个同类型数值中的较小值（支持整数与浮点）。

### `math:max/2`

```cer
max<T>(a: T, b: T): T
```

返回两个同类型数值中的较大值（支持整数与浮点）。

### `math:clamp/3`

```cer
clamp<T>(x: T, lo: T, hi: T): T
```

将 `x` 限制在闭区间 `[lo, hi]` 内。

### `math:sign/1`

```cer
sign<T: Integer>(x: T): i64
```

返回整数符号：正数返回 `1`，负数返回 `-1`，零返回 `0`。

### `math:is_even/1`

```cer
is_even<T: Integer>(n: T): bool
```

判断整数是否为偶数。

### `math:is_odd/1`

```cer
is_odd<T: Integer>(n: T): bool
```

判断整数是否为奇数。

### `math:pow/2`

```cer
pow<T: Integer>(base: T, exp: u64): T
```

使用快速幂计算 `base` 的 `exp` 次方。

### `math:gcd/2`

```cer
gcd<T: Integer>(a: T, b: T): T
```

计算非负最大公约数。结果超出原整数类型范围时报告算术溢出。

### `math:lcm/2`

```cer
lcm<T: Integer>(a: T, b: T): T
```

计算两个整数的最小公倍数（任一参数为 0 时返回 0）。

### `math:sin/1`

```cer
sin(x: f64): f64
```

以弧度计算正弦值。 输入超出定义域时报告算术错误。

### `math:sqrt/1`

```cer
sqrt(x: f64): f64
```

返回非负实数的平方根。 输入超出定义域时报告算术错误。

### `math:log/1`

```cer
log(x: f64): f64
```

返回正实数的自然对数。 输入超出定义域时报告算术错误。

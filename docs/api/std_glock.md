# 模块 `std_glock`

基于 eGLock（AICells，MIT）的同域分槽键锁。

## 导出类型

### `struct LockPool`

```cer
struct LockPool { slots: Vec<u64> }
```

### `struct LockKey`

```cer
struct LockKey { table: Option<u64>, bytes: Binary }
```

### `struct LockRead`

```cer
struct LockRead { target: LockKey, fallback: Option<Binary> }
```

### `struct LockWrite`

```cer
struct LockWrite { target: LockKey, value: Option<Binary> }
```

### `enum Txn<T>`

```cer
enum Txn<T> {
    Keep(T),
    Write({T, Vec<LockWrite>})
}
```

## 导出函数

### `std_glock:new/1`

```cer
new(stripes: u64): Result<LockPool, String>
```

由长期存活的 Actor 创建，再把同一个锁池传给所有参与者。

### `std_glock:close/1`

```cer
close(pool: LockPool): Result<bool, String>
```

### `std_glock:slot/2`

```cer
slot(pool: LockPool, bytes: Binary): Result<u64, String>
```

哈希碰撞使不同键共用锁槽。相同字节串总是映射到同一槽。

### `std_glock:key/1`

```cer
key(bytes: Binary): LockKey
```

### `std_glock:table_key/2`

```cer
table_key(table: u64, bytes: Binary): LockKey
```

### `std_glock:try_lock/2`

```cer
try_lock(pool: LockPool, bytes: Binary): Result<bool, String>
```

### `std_glock:lock/2`

```cer
lock(pool: LockPool, bytes: Binary): Result<bool, String>
```

### `std_glock:lock_timeout/3`

```cer
lock_timeout(pool: LockPool, bytes: Binary, timeout_ms: u64): Result<bool, String>
```

### `std_glock:release/2`

```cer
release(pool: LockPool, bytes: Binary): Result<bool, String>
```

### `std_glock:holder/2`

```cer
holder(pool: LockPool, bytes: Binary): Result<Option<u64>, String>
```

### `std_glock:holders/2`

```cer
holders(pool: LockPool, keys: Vec<Binary>): Result<Vec<Option<u64>>, String>
```

### `std_glock:try_lock_many/2`

```cer
try_lock_many(pool: LockPool, keys: Vec<Binary>): Result<bool, String>
```

### `std_glock:lock_many__cel_arity_3/3`

```cer
lock_many__cel_arity_3(pool: LockPool, keys: Vec<Binary>, timeout_ms: u64): Result<bool, String>
```

### `std_glock:lock_many__cel_arity_2/2`

```cer
lock_many__cel_arity_2(pool: LockPool, keys: Vec<Binary>): Result<bool, String>
```

### `std_glock:release_many/2`

```cer
release_many(pool: LockPool, keys: Vec<Binary>): Result<bool, String>
```

### `std_glock:lock_apply__cel_arity_3/3`

```cer
lock_apply__cel_arity_3<T>(pool: LockPool, bytes: Binary, action: Fn<Result<T, String>>): Result<T, String>
```

### `std_glock:lock_apply__cel_arity_4/4`

```cer
lock_apply__cel_arity_4<T>(pool: LockPool, bytes: Binary, action: Fn<Result<T, String>>, timeout_ms: u64): Result<T, String>
```

### `std_glock:lock_apply_many__cel_arity_4/4`

```cer
lock_apply_many__cel_arity_4<T>(pool: LockPool, keys: Vec<Binary>, action: Fn<Result<T, String>>, timeout_ms: u64): Result<T, String>
```

### `std_glock:lock_apply_many__cel_arity_3/3`

```cer
lock_apply_many__cel_arity_3<T>(pool: LockPool, keys: Vec<Binary>, action: Fn<Result<T, String>>): Result<T, String>
```

### `std_glock:lock_get__cel_arity_3/3`

```cer
lock_get__cel_arity_3(pool: LockPool, reads: Vec<LockRead>, timeout_ms: u64): Result<Vec<Option<Binary>>, String>
```

### `std_glock:lock_get__cel_arity_2/2`

```cer
lock_get__cel_arity_2(pool: LockPool, reads: Vec<LockRead>): Result<Vec<Option<Binary>>, String>
```

### `std_glock:txn__cel_arity_4/4`

```cer
txn__cel_arity_4<T>(pool: LockPool, reads: Vec<LockRead>, action: Fn<Vec<Option<Binary>>, Result<Txn<T>, String>>, timeout_ms: u64): Result<T, String>
```

### `std_glock:txn__cel_arity_3/3`

```cer
txn__cel_arity_3<T>(pool: LockPool, reads: Vec<LockRead>, action: Fn<Vec<Option<Binary>>, Result<Txn<T>, String>>): Result<T, String>
```


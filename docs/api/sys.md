# 模块 `sys`

查询当前运行域中的 Actor 状态。

## 导出函数

### `sys:self_id/0`

```cer
self_id(): Result<u64, String>
```

获取当前 Actor 的数字标识。

### `sys:get_status/1`

```cer
get_status(id: u64): Result<String, String>
```

返回 busy、starting、waiting、runnable、idle、stopping 或 closed。
Actor 已退出或运行域目录暂时繁忙时返回 Err。

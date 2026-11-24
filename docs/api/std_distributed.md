# 模块 `std_distributed`

OTP 分布式节点状态查询与集群视图封装模块。

## 导出类型

### `struct ClusterSnapshot`

```cer
struct ClusterSnapshot { local_node: String, peers: Vec<String>, peer_count: u64 }
```

集群节点快照：本机节点名、已连接对端列表与对端数量。

## 导出函数

### `std_distributed:self_node/0`

```cer
self_node(): String
```

返回当前节点的完整节点名（如 `alpha@127.0.0.1`）。

### `std_distributed:peers/0`

```cer
peers(): Vec<String>
```

返回当前已连接的远程节点名称列表。

### `std_distributed:peer_count/0`

```cer
peer_count(): u64
```

返回当前已连接的远程节点数量。

### `std_distributed:is_connected/1`

```cer
is_connected(target: String): bool
```

判断指定目标节点名当前是否处于已连接状态。

### `std_distributed:snapshot/0`

```cer
snapshot(): ClusterSnapshot
```

获取当前节点的集群连接快照。


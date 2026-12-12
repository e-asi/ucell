# 模块 `erpc`

serve-node 可将 erpc::Endpoint 以 cel.erpc 名导出，仅公开 Invoke，并用启动参数列出 module:function/arity。
对已注册的 Cel 节点调用公开函数。服务端启动时明确指定模块、函数、元数和允许解码的 atom。

## Actor

### `actor Endpoint`（version 1）

只执行已配置的模块函数，入参和回复使用 UCT 编码。

- `Init(exports: Vec<{atom, atom, u64}>, atoms: Vec<atom>): bool`
- `Invoke(mod_name: atom, fun_name: atom, args: Vec<Binary>): Result<Binary, String>`

## 导出函数

### `erpc:start/2`

```cer
start(exports: Vec<{atom, atom, u64}>, allowed_atoms: Vec<atom>): Result<ActorRef<Endpoint>, String>
```

在本节点注册 RPC 服务。已有同名服务时返回 Err，保留原服务的配置。

### `erpc:call/5`

```cer
call(node: String, mod_name: atom, fun_name: atom, args: Vec<Term>, timeout_ms: u64): Result<Term, String>
```

在已连接节点调用允许的函数。返回传输错误、远端错误或超时，超时后取消本地等待。
返回的自定义 atom 需要使用原始字节入口 call_bytes/5 后显式解码。

### `erpc:multicall/5`

```cer
multicall(nodes: Vec<String>, mod_name: atom, fun_name: atom, args: Vec<Term>, timeout_ms: u64): Result<Vec<Result<Term, String>>, String>
```

在并行投递后按节点输入顺序收集回复，所有节点共享同一等待期限。

### `erpc:call_bytes/5`

```cer
call_bytes(node: String, mod_name: atom, fun_name: atom, args: Vec<Binary>, timeout_ms: u64): Result<Binary, String>
```

透传 UCT 编码的参数与返回值，调用方可用自己的 atom 白名单解码。

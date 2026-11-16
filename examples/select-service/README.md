# select、request/receive 与原生 Actor

这批 .cer 源码使用普通 fn/on，由编译器沿调用链推导挂起，不要求写 async/await；旧写法只为兼容保留。

普通服务 Shared 跨 Actor 自动回收已补：状态、执行帧、消息/Ref 回复和监督重启参数共同保留 cell，最后根释放后自动清理。常驻示例同源受管/原生各八请求，包含错误恢复与同回合释放 140 个 cell：

    target/debug/ucell.exe serve examples/select-service/shared_auto.cer --actor Root
    node examples/select-service/shared-auto-check.cjs

[语义与宿主 Lease](../../docs/服务Shared跨Actor自动回收.md)、[开发记录](../../工程记录/服务Shared跨Actor自动回收-2026-11-16.md)。

2026-11-16 Shell Shared 后端与资源清理已补：同一个 `.cer` 计数模块可供服务和 Shell 调用，两个回调跨命令共享 cell，最后别名删除后回收；失败/取消/超时、reset 和会话结束接清理。Shell 的会话清理范围见[说明](../../docs/ShellShared后端与资源清理.md)。

    target/debug/ucell.exe shell --module-root examples/select-service --json
    node examples/select-service/shared-shell-check.cjs

将 [shared-shell.input.txt](shared-shell.input.txt) 逐行输入 Shell。脚本验证受管/LLVM 原生共享模块生命周期，以及 Shell 执行/check 各十请求。

2026-11-16 新增匿名函数与 Shared 可变捕获。Creator 内部创建 cell 并返回两个匿名回调；入口停止 Creator 后，让两个 Worker 并发累加，验证总计 7，再显式关闭：

    target/debug/ucell.exe run-project examples/select-service shared_callbacks --json
    node examples/select-service/anonymous-shared-check.cjs

脚本覆盖受管/原生的跨 Actor 生命周期、Owned 快照、swap、溢出及关闭，并验证按值匿名回调的 Shell 连续提交。源码见 [shared_callbacks.cer](shared_callbacks.cer)、[service/shared_callbacks.cer](service/shared_callbacks.cer)、[shared_snapshots.cer](shared_snapshots.cer)；[接口和资源边界](../../docs/匿名函数与共享可变捕获.md)。Shared 当前通过独立 cell Actor 提供，需显式 close，Shell cell 后端仍待开发。

2026-11-16 后续新增显式按值捕获、泛型函数值和 Shell 会话内保留。`fn_ref(function,captures...)` 可把配置保存在回调环境中；BatchStore 通过 Configure 请求安装编码闭包，泛型解析链和导出沿 request/receive 运行：

    target/debug/ucell.exe run-project examples/select-service closures --json
    node examples/select-service/closures-check.cjs

脚本覆盖同源码受管/原生服务及十次 Shell 提交；闭包创建不重放，兼容重定义更新代码，不兼容或失败提交保留原会话。[入口](closures.cer)、[语义和边界](../../docs/闭包捕获与Shell会话保留.md)。会话值在进程退出后清空。

2026-11-16 新增带挂起和 ? 的列表/Map/Binary 推导式，以及 `Fn<参数...,返回>` / `fn_ref(具名函数)` 回调。新三模块批量 JSON Actor 服务通过 request/receive 提交，坏批次保持旧状态，导出使用挂起 Binary 生成器：

    target/debug/ucell.exe run-project examples/select-service batch --json
    node examples/select-service/collections-check.cjs

脚本分别运行受管和原生服务及精确表达式场景。源码见 [batch.cer](batch.cer)、[service/batch.cer](service/batch.cer)、[protocol/transform.cer](protocol/transform.cer) 与 [collections.cer](collections.cer)；[语义及剩余边界](../../docs/挂起推导式与函数值.md)。

本批新增 ? 跨挂起和聚合/访问/嵌套写入中的挂起。TCP process 用 ? 串起 UTF-8、JSON 与写回，Session 先关闭 socket 再传播结果；常驻 Add 先 stop Decoder 再传播解析错误，Lookup 演示 Option 提前返回。

    node examples/select-service/propagation-check.cjs
    node examples/select-service/expressions-check.cjs
    node examples/select-service/failures-check.cjs

分别验证常驻七请求、复杂表达式精确求值顺序、错误 UTF-8/JSON 帧的提前返回和资源关闭，均覆盖受管/原生。源码见 [expressions.cer](expressions.cer)、[resident.cer](resident.cer) 与 [service/session.cer](service/session.cer)。[语义及边界](../../docs/错误传播与复杂挂起表达式.md)。

## 请求、选择、接收

    let first:Ref=request(worker1,Worker::Load("a"));
    let second:Ref=request(worker2,Worker::Load("b"));
    let refs:Vec<Ref>=vec_from([first,second]);
    let ready:Result<Option<u64>,String>=select(refs,1000);

按 ready 的索引接收对应 Ref：Some(0) 对应 first，Some(1) 对应 second。receive(first,Worker::Load,0) 的结果是 Result<Option<T>,String>。

select(refs, timeout_ms) 只报告就绪下标，不消费回复、不取消请求；超时为 Ok(None)。未选中和迟到回复仍可继续 receive，需要取消时显式 cancel_request。选择和接收必须发生在拥有该 Ref 邮箱的同一 Actor。

对尚未创建 Ref 的独立计算，可用函数分支便利形式：

    fn deadline(ms:u64)->Event {
        std::time::sleep_ms(ms);
        return Event::Timeout(ms);
    }
    let event:Event=select(packet(socket),deadline(200));

2..8 个命名分支返回同一类型；异构结果通过普通 enum 包装，见 [protocol/event.cer](protocol/event.cer)。支持普通函数、标准库隐式挂起、同步分支、嵌套和 unit。复杂/泛型工作放进具体签名的普通包装函数。

便利形式内部创建作用域任务，走 request、Ref 就绪选择及类型化接收，选中后取消其余任务。参数先求值再按所有权移动，共享 Owned 输入需 clone。任务上下文独立，需要操作调用者 Actor 时显式传 ActorRef，在任务内用 request/receive。不要把调用者已有 Ref 放进任务内 receive，应在调用者用 select(refs, timeout)。

取消不撤销外部副作用，取消中的读写可能关闭 stream，不能重用超时半包流。胜出任务新建的监听器/socket 把回收责任交给调用者，后者正常关闭。便利形式会取消输掉的任务，已有 Ref 选择则保留未选中请求。

## TCP 服务

app.cer 在函数分支中创建监听器，用 request/receive 调用 Session；Session 选择读帧或定时器，处理 JSON 并保存状态。处理一次正常连接和一次半包超时后退出。

    cargo build -p ucell -p ucellc --locked --offline
    .\target\debug\ucell.exe run-project examples/select-service app --allow-io --json -- 127.0.0.1:9100
    .\target\debug\ucell.exe run-project examples/select-service app --native-segments target/select-native --allow-io --json -- 127.0.0.1:9100

客户端发送四字节大端长度 + UTF-8 JSON。node examples/select-service/smoke.cjs 自动检查同源码两后端、分片 JSON、半包超时和端口释放。

## 常驻原生 Actor

    .\target\debug\ucell.exe serve examples/select-service/resident.cer --actor Store --native-segments target/store-native --output-bytes 64

输入每行一个请求：

    Add("7")
    Fair(20000)
    Snapshot()
    Log("hello")
    :quit

同一个 Store 连续处理请求，保留 Vec<Json> 状态；Add 创建 Decoder，用 request/receive 等待解析。print 捕获在每次 NDJSON 响应的 stdout 字段，受单请求及共享输出额度限制，不直接写协议输出。DLL 编译一次复用于后续请求。

node examples/select-service/resident-check.cjs 验证受管/原生各六次请求、Owned 状态、子 Actor、输出额度恢复、一次构建及 check-only 无输出目录。node examples/select-service/native-check.cjs 检查 Owned、错误恢复、fuel/深度、UTF-8/NUL/数字输出和输出额度。均为有限功能检查，不做性能测量。

Fair 同时向 Probe 和 Summer 发请求，通过 select/receive 取结果；Summer 的普通 sum_work 辅助函数做长计算。Fair(20000) 返回 199990000 并保存到 Owned 状态，输出 start|done 只出现一次。node examples/select-service/resume-check.cjs 检查同源码受管/原生结果、跨多轮执行、总燃料耗尽后不提交候选、下一次请求仍可服务。确定性的库级检查另验证：一个 Actor 持续计算时，后来提交到其他 Actor 的请求仍可完成，并能取消计算后复用原 Actor。

## 原生边界

显式 --native-segments 支持 run/run-project/eval 和本地 serve，计算段和普通 helper 执行 LLVM 机器码，没有 MIR 回退。当前 Windows x64，需 clang 和配套 Rust 值运行库；--check 仅验证 IR，不写目录、构建/加载 DLL 或启动 VM。usage.json 记录执行次数及 fallback=false。

宿主管理邮箱、异步帧、状态事务、调度与 I/O，堆指针不跨挂起保存。段内已采用最多 16 个 MIR 操作的原生检查点，宿主保存控制位置、逻辑寄存器与 helper 父栈，让出后继续，不重放输出。量子上限默认 16,384 并受调度器 poll 预算约束；请求总燃料/期限不重置。usage.json 新增 yields 和恢复模型记录。

这不是任意机器指令抢占：单个 codec/集合/复制和清理仍不可中断，同一 Actor 不重入业务处理器。原生热更新、远程常驻节点、Shell、完整 Guest ABI 以及 Linux/跨机、性能/内存工具验收后置。[实现和边界](../../docs/通用select与原生Actor异步执行段.md)。

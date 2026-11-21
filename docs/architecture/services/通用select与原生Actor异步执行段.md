# select、隐式挂起与原生 Actor 执行段

2026-11-16 后续：[挂起推导式与函数值](../../language/挂起推导式与函数值.md)已接通三类生成器/筛选/输出及具体回调，普通 fn/on、request/receive 和隐式挂起保持；旧待办按该范围更新。

2026-11-15 当前接口：普通 fn/on、request/receive 与隐式挂起。前批推广 await select 不符合既有迁移方向，本批已修正。旧显式语法保留兼容；内部续延节点和模块名仍可能含 async/await，不要求用户书写。

现已补 [? 跨挂起与复杂表达式](../../language/错误传播与复杂挂起表达式.md)，同一 .cer 服务的受管/原生路径共用前端展开与早退语义。当前示例的解析、回复和资源关闭已使用这些能力。

## Ref 选择

    a:Ref=request(left,Worker::Load("a"));
    b:Ref=request(right,Worker::Load("b"));
    refs:Vec<Ref>=vec_from([a,b]);
    ready:Result<Option<u64>,String>=select(refs,1000);

select 在当前 Actor 邮箱中等待，返回输入 Vec 中就绪回复的下标，超时为 Ok(None)，故障为 Err。列表、超时、容量和入箱时序沿用 wait_any。选择不消费回复，随后 receive(ref,Worker::Load,0) 取得 Result<Option<T>,String>。未选中、超时及晚回复继续保留，需要停止时显式 cancel_request。

Ref 关联邮箱属于创建请求的 Actor。选择和接收保持在该 Actor，不可把 receive 移到另一任务访问原邮箱。select(receive(...),receive(...)) 明确拒绝并提示 Ref 列表写法。[既有 Ref 规则](../../language/Ref与选择性接收.md)。

## 函数分支便利形式

    fn timer(ms:u64)->Event {
        std::time::sleep_ms(ms);
        return Event::Timeout(ms);
    }
    event:Event=select(read(socket),timer(200));

普通命名函数可以同步计算，也可以沿 helper 链隐式挂起。2..8 支，每份源码最多 32 处便利形式，每处最多 32 个捕获参数。返回同一类型，可为标量、Owned、enum、Result 或 `void`；异构事件用 enum，泛型工作通过具体包装函数，支持嵌套。不引入一等 future/闭包。

便利形式内部创建私有作用域任务，通过 request、Ref 选择及类型化接收返回胜出结果。业务 Err 是正常值，运行故障使选择失败；同时就绪不保证固定顺序/公平性。已有 call 分支保留兼容，新应用示例用 request/receive。

输入先求值再按所有权移动，共享 Owned 须 clone。任务不共享调用者 self 或可变状态；需要操作 Actor 时传明确 ActorRef。任务绑定调用者当前调用帧，结束、取消或故障清理任务与 Ref，晚结果不积累配额；正常胜出后取消其余任务。已有 Ref 选择不自动取消。

胜出任务创建的资源移交给调用者，确认丢失时关闭未发布资源。取消不回滚外部副作用；取消流读写可能关闭连接，以隔离半包/部分写。原有 socket 控制权规则保持。

## 原生执行

    ucell run-project examples/select-service app --native-segments target/native-service --allow-io --json -- 127.0.0.1:9100
    ucell serve examples/select-service/resident.cer --actor Store --native-segments target/native-store

当前支持 Windows x64 的 run/run-project/eval 和本地 serve；普通 main 也可显式启用。检查、单态化、Owned 分段后，入口和目录处理器的分段及普通 helper 进一步拆成最多 16 个 MIR 操作的 LLVM 计算检查点。普通 helper 调用前切开检查点，宿主显式调用栈保存返回位置；计算与 codec/print 仍执行机器码，没有运算解释回退。

单个编译映像最多 16,384 个检查点、64 MiB IR，超限在启动 VM 前拒绝。

原生布局桥接标量、String/Binary、Vec/Map、聚合、Option/Result/enum 及合法数组/切片，跨挂起前转回逻辑值，不把原生指针存入帧/消息/状态。模块随计划/帧存活；常驻服务编译一次，后续请求共享引擎和 Actor 状态，每请求建立独立预算，子消息继承共享额度。

段内现在可让出并继续：保存基本块、操作游标、前驱、类型化寄存器及普通 helper 父栈；检查点成功后一次安装输出再推进游标，恢复不重放已经执行的计算或输出。Phi 合流并行转移，分支/调用/返回由宿主做控制管理。检查点返回前释放其原生临时分配，跨调度仅保存逻辑值，允许工作线程迁移。此路径是“宿主续延 PC + LLVM 计算”，不保存机器指令地址或 C/Rust 调用栈。

执行到量子边界返回 Yielded，复用现有 Actor 调度令牌。调度器每隔至多八次派发主动检查全局注入队列，避免持续本地任务遮住后来提交的任务；这是周期性就绪队列公平性，不是实时期限承诺。让出允许其他 Actor 运行，同一 Actor 的当前处理器仍保持独占，状态只在最终成功时提交。

print、print_i64、print_u64、print_bool 经宿主有界回调捕获，支持 UTF-8/NUL、完整整数范围和既有 bool 0/1 格式，不调用 printf 写协议输出。输出计入请求/共享额度、内存和计算量，超限为 E_OUTPUT；故障前已捕获字节保留。新增 begin_v2 私有计量 ABI，旧不配套静态值库无法静默链接。

目录保留 IR、DLL、导出文件和 usage.json，后端为 llvm-owned-checkpoints-v2，记录检查点 executions、yields、controlSteps、checkpointMaxOperations、schedulingFuelLimit、resumeState=host-pc-logical-registers 及 fallback=false；常驻请求结束更新报告。UCELL_CLANG 和 UCELL_VALUE_RUNTIME_LIBRARY 可指定配套工具；默认构建本地静态值库。--check 只验证 IR，不写目录、构建/加载 DLL 或启动 VM。一次性显式请求期限包括准备耗时。

## 当前边界

- 段内恢复已接通。原有宿主配置字段 segment_fuel 保留名称兼容，现在表示每轮调度燃料上限，默认 16,384、可配置 1..1,000,000；实际再取 poll 预算的较小值。用完量子让出，不再把整个长段直接判为 E_FUEL；请求总燃料、共享额度和期限始终累计、不随让出重置。
- 让出发生在有界检查点之间；当前检查点最多 16 个 MIR 操作，单个大 codec/集合/复制及清理仍是不可分割操作，可能超过剩余量子。不是任意机器指令抢占，也没有硬实时公平保证。原生计费与 MIR 不逐指令等价，本批无性能结论。
- 有共享预算、取消/期限、内存/深度和分配失败检查；不是 OS 沙箱，完整内存工具验收后置。
- 本地 serve 已接通，原生 serve-node、Shell、热更新和完整 Guest ABI 仍待开发，范围外明确拒绝。发布接口也拒绝原生计划热更新。
- Linux/跨机、长稳、性能和全量验收后置，完整 1.0 未完成。

[可运行示例](../../../examples/select-service/README.md)覆盖真实 JSON/TCP、常驻长计算和额度恢复。[当前段内恢复与调度结果](../../工程记录/原生Actor段内恢复与公平调度-2026-11-15.md)；[隐式挂起批次](../../工程记录/select隐式挂起与常驻原生Actor-2026-11-15.md)及更早记录保留历史边界。

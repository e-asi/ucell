//! One WebSocket request samples exactly one visible view. IDs travel as strings.
use super::{cursor, host, json, list_page, Handle, Json, Modules, Names, SocketAddr, PAGE};
use ucell_nested_vm::scheduled_actor::observer::{ObserverResource, TraceSession};
type Response = Result<Option<Json>, &'static str>;
fn group(title: &str, fields: Json) -> Json {
    json!({"title":title,"fields":fields})
}
fn page(mut records: Vec<(u64, Json)>) -> Json {
    let more = records.len() > PAGE;
    records.truncate(PAGE);
    let next = records.last().filter(|_| more).map(|r| r.0.to_string());
    json!({"rows":records.into_iter().map(|r|r.1).collect::<Vec<_>>(),"next":next})
}
macro_rules! available {
    ($e:expr) => {
        match $e {
            Some(v) => v,
            None => return Ok(None),
        }
    };
}
fn ident(q: &Json, key: &str) -> Result<u64, &'static str> {
    q[key]
        .as_str()
        .and_then(|s| s.parse().ok())
        .ok_or("无效的 ID")
}
pub(super) async fn sample(
    h: &Handle,
    q: &Json,
    names: &Names,
    modules: &Modules,
    local: SocketAddr,
    peer: SocketAddr,
    trace: &mut Option<TraceSession>,
) -> Response {
    let after = cursor(q)?;
    let io_group = |s: &ucell_nested_vm::std_io::Stats,
                    workers: usize,
                    max_inflight: usize,
                    budget: usize,
                    sockets: usize| {
        group(
            "标准 I/O 驱动",
            json!([
                ["文件线程", workers],
                ["在途操作", s.inflight],
                ["操作容量", max_inflight],
                ["请求内存", s.request_bytes, "B"],
                ["请求预算", budget, "B"],
                ["已提交", s.submitted],
                ["已交付", s.delivered],
                ["已丢弃", s.discarded],
                ["套接字 / 协议句柄", s.sockets],
                ["句柄容量", sockets]
            ]),
        )
    };
    let transport = || {
        group(
            "Observer 连接",
            json!([
                ["监听地址", local.to_string()],
                ["客户端", peer.to_string()],
                ["传输", "WebSocket"],
                ["路径", "/stream"]
            ]),
        )
    };
    let mut data = json!({"rows":[],"next":null});
    match q["view"].as_str() {
        Some("system") => {
            let s = available!(h.summary());
            let (domain, up, max) = available!(h.identity());
            let (injector, workers) = available!(h.scheduler());
            let host = host::sample();
            let io = available!(h.io());
            let cpus = std::thread::available_parallelism().ok().map(|n| n.get());
            let total = workers
                .iter()
                .map(|w| w.0)
                .fold(injector, usize::saturating_add);
            data["groups"] = json!([
                group(
                    "System and Architecture · 系统与架构",
                    json!([
                        ["UCell 版本", ucellc_project::RUNTIME_VERSION],
                        ["VM 域", domain.to_string()],
                        ["进程 PID", std::process::id()],
                        ["操作系统", std::env::consts::OS],
                        ["编译目标", ucellc_project::BUILD_TARGET],
                        ["目标架构", std::env::consts::ARCH],
                        ["字长", usize::BITS / 8, "B"],
                        [
                            "字节序",
                            if cfg!(target_endian = "little") {
                                "little-endian"
                            } else {
                                "big-endian"
                            }
                        ]
                    ])
                ),
                group(
                    "Memory Usage · 内存使用",
                    json!([
                        ["进程常驻内存", host.rss, "B"],
                        ["常驻峰值", host.peak, "B"],
                        ["私有提交", host.commit, "B"],
                        ["Atom 名称载荷", ucellc_mir::atom::atom_name_bytes(), "B"],
                        ["待收回复载荷", s.waits.reply_bytes, "B"],
                        ["I/O 请求预留", io.as_ref().map(|x| x.0.request_bytes), "B"]
                    ])
                ),
                group(
                    "CPUs and Threads · CPU 与线程",
                    json!([
                        ["可用逻辑 CPU", cpus],
                        ["调度线程", s.workers],
                        ["已停放调度线程", workers.iter().filter(|w| w.1).count()],
                        ["文件工作线程", io.as_ref().map(|x| x.1)],
                        ["并行调度", s.workers > 1]
                    ])
                ),
                group(
                    "Statistics · 运行统计",
                    json!([
                        ["VM 运行时间", up, "ms"],
                        ["就绪队列", total],
                        ["等待项", s.waits.pending],
                        ["就绪等待项", s.waits.ready],
                        ["定时与截止项", s.waits.deadline_entries],
                        ["进程 I/O 输入", host.read, "B"],
                        ["进程 I/O 输出", host.write, "B"]
                    ])
                ),
                group(
                    "System statistics / limit · 资源与上限",
                    json!([
                        ["Actors", format!("{} / {}", s.actors, max)],
                        [
                            "Atoms",
                            format!(
                                "{} / {}",
                                ucellc_mir::atom::atom_count(),
                                ucellc_mir::atom::configured_limit()
                            )
                        ],
                        ["共享表", s.tables],
                        [
                            "I/O 句柄",
                            io.as_ref().map(|x| format!("{} / {}", x.0.sockets, x.4))
                        ],
                        ["回复内存预算", s.waits.reply_budget, "B"]
                    ])
                )
            ]);
        }
        Some("load") => {
            let waits = available!(h.waits());
            let host = host::sample();
            let (injector, workers) = available!(h.scheduler());
            let queue = workers
                .iter()
                .map(|w| w.0)
                .fold(injector, usize::saturating_add);
            data["charts"] = json!([
                ["cpu", "进程 CPU", "%", host.cpu_us, "cpu"],
                ["queue", "调度队列", "项", queue],
                ["rss", "进程常驻内存", "B", host.rss],
                ["read", "进程 I/O 输入", "B/s", host.read, "rate"],
                ["write", "进程 I/O 输出", "B/s", host.write, "rate"],
                ["waits", "待唤醒等待项", "项", waits.pending]
            ]);
            let start = after.unwrap_or(0).min(usize::MAX as u64) as usize;
            let cpu = available!(h.worker_cpu_micros(start, PAGE));
            data["rows"]=json!(workers.iter().enumerate().skip(start).take(PAGE).map(|(i,(n,idle))|json!({"cells":[i,if *idle{"parked"}else{"awake"},n],"cpu":cpu.get(i-start).copied().flatten()})).collect::<Vec<_>>());
            let end = after.unwrap_or(0).saturating_add(PAGE as u64);
            if end < workers.len() as u64 {
                data["next"] = json!(end.to_string());
            }
        }
        Some("memory") => {
            let waits = available!(h.waits());
            let host = host::sample();
            let io = available!(h.io());
            let table_query = json!({"view":"tables","cursor":q["cursor"]});
            data = available!(list_page(h, &table_query, names)?);
            #[cfg(feature = "fast-alloc")]
            let policy = format!(
                "mimalloc ≤ {} KiB / System",
                ucell_allocator::SMALL_LIMIT / 1024
            );
            #[cfg(not(feature = "fast-alloc"))]
            let policy = "宿主分配器".to_string();
            data["groups"] = json!([
                group(
                    "进程与分配器",
                    json!([
                        ["分配策略", policy],
                        ["常驻", host.rss, "B"],
                        ["常驻峰值", host.peak, "B"],
                        ["私有提交", host.commit, "B"]
                    ])
                ),
                group(
                    "VM 内存归属",
                    json!([
                        ["等待回复", waits.reply_bytes, "B"],
                        ["回复预算", waits.reply_budget, "B"],
                        ["I/O 预留", io.as_ref().map(|x| x.0.request_bytes), "B"],
                        ["Atom 名称载荷", ucellc_mir::atom::atom_name_bytes(), "B"],
                        ["共享表数量", data["total"]]
                    ])
                )
            ]);
            #[cfg(not(feature = "fast-alloc"))]
            if q["allocator"] == true {
                data["report"] = json!("当前构建使用系统分配器，分配器未提供内部统计。");
            }
            #[cfg(feature = "fast-alloc")]
            if q["allocator"] == true {
                data["report"] = json!(ucell_allocator::observer_report());
            }
        }
        Some("applications") => {
            let ((groups, children, names_count, restarts, exits), edges) =
                available!(h.supervision(after, PAGE + 1));
            let linked = (modules.linked)();
            data=page(edges.into_iter().map(|e|(e.id,json!({"actor":e.current.map(|id|id.to_string()),"cells":[e.parent.to_string(),e.id.to_string(),e.current.map(|id|id.to_string()),names.get(&e.kind).cloned().unwrap_or_else(||format!("{:032x}",e.kind)),e.phase,format!("{:?}",e.policy),e.strategy]}))).collect());
            data["groups"] = json!([group(
                "应用与监督树",
                json!([
                    ["应用", modules.app.as_ref().map(|a| &a.0)],
                    ["版本", modules.app.as_ref().map(|a| &a.1)],
                    ["入口模块", linked.last()],
                    ["静态链接模块", linked.len()],
                    ["监督组", groups],
                    ["子规格", children],
                    ["注册名", names_count],
                    ["累计重启", restarts],
                    ["累计退出", exits]
                ])
            )]);
        }
        Some("modules") => {
            let linked = (modules.linked)();
            let dynamic = modules.dynamic.try_read().ok().map(|v| v.clone());
            let dynamic = available!(dynamic);
            let start = after.unwrap_or(0).min(usize::MAX as u64) as usize;
            let total = linked.len() + dynamic.len();
            data["rows"] = json!((start..total)
                .take(PAGE)
                .map(|i| {
                    let (n, kind) = if i < linked.len() {
                        (&linked[i], "静态链接")
                    } else {
                        (&dynamic[i - linked.len()], "动态代码映像")
                    };
                    json!({"cells":[n,kind]})
                })
                .collect::<Vec<_>>());
            let end = start.saturating_add(PAGE);
            if end < total {
                data["next"] = json!(end.to_string());
            }
        }
        Some("actors" | "tables" | "rows") => return list_page(h, q, names),
        Some("detail") => {
            let id = ident(q, "actor")?;
            let (a, name, queue, fields) = available!(h.detail(id)?);
            data["groups"] = json!([
                group(
                    "进程信息",
                    json!([
                        ["Actor ID", id.to_string()],
                        ["类型", name.as_ref()],
                        ["状态", a.status],
                        ["待处理消息", a.pending],
                        ["处理函数", a.handler],
                        ["调用序号", a.turn_id.map(|n| n.to_string())],
                        ["代码版本", a.code_version],
                        ["状态模式版本", a.schema_version],
                        ["距截止", a.deadline_ms, "ms"]
                    ])
                ),
                group(
                    "状态与邮箱预览",
                    json!([
                        ["状态字段（前 48 项）", fields.join(", ")],
                        [
                            "普通邮箱（处理器 ID / 参数字节，前 48 条）",
                            queue
                                .iter()
                                .map(|(id, bytes)| format!("{id} / {bytes} B"))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ]
                    ])
                )
            ]);
            data["rows"] = json!(a
                .stack
                .iter()
                .take(PAGE)
                .map(|f| json!({"cells":[f.function,f.file,f.line,f.column,f.waiting_for]}))
                .collect::<Vec<_>>());
        }
        Some(view @ ("ports" | "sockets")) => {
            let io = available!(h.io());
            let mut groups = vec![transport()];
            if let Some((s, w, m, b, n)) = io {
                groups.push(io_group(&s, w, m, b, n));
            }
            let rows = available!(h.resources(view == "ports", after, PAGE + 1).await);
            data=page(rows.into_iter().map(|r|match r{
   ObserverResource::Port{id,owner,protocol,parent}=>(id,json!({"cells":[id.to_string(),protocol,owner.map(|id|id.to_string()),parent.map(|id|id.to_string())]})),
   ObserverResource::Socket{id,owner,socket:s}=>(id,json!({"cells":[id.to_string(),owner.to_string(),s.protocol,s.kind,s.local.map(|s|s.to_string()),s.peer.map(|s|s.to_string()),s.reads,s.writing,s.buffered,s.handshake,s.local.map(|s|if s.is_ipv4(){"IPv4"}else{"IPv6"}),s.descriptor.to_string()]}))
  }).collect());
            data["groups"] = json!(groups);
        }
        Some("trace") => {
            if q["watch"] == true {
                let actor = if q["actor"].is_null() {
                    None
                } else {
                    Some(ident(q, "actor")?)
                };
                let sub = match trace {
                    Some(s) => s,
                    None => trace.insert(available!(h.trace())),
                };
                let (events, lost) = available!(sub.page(after, actor, PAGE + 1));
                data=page(events.into_iter().map(|e|(e.seq,json!({"cells":[e.seq.to_string(),e.micros,e.actor.to_string(),e.event,e.handler]}))).collect());
                data["groups"] = json!([group(
                    "追踪会话",
                    json!([
                        ["状态", "采集中"],
                        ["环形缓冲区", 512],
                        ["覆盖或锁竞争丢弃", lost]
                    ])
                )]);
            } else {
                data["groups"] = json!([group(
                    "追踪会话",
                    json!([
                        ["状态", "已停止"],
                        ["事件", "创建、投递、接收、执行完成、失败、调度、退出"]
                    ])
                )]);
            }
        }
        _ => return Err("Unknown view"),
    }
    Ok(Some(data))
}

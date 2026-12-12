"use strict";
window.CelPerformanceReading = [
    {
        id: 'actor-request-cost',
        group: 'performance',
        title: { zh: '一次 Actor 请求的时间花在哪里？', en: 'Where does an Actor request spend its time?' },
        summary: {
            zh: '消息从邮箱到达 Handler，可能在排队、计算和等待 I/O 上分别花费时间。目标 Actor 空闲且没有更早的消息时，符合条件的本地短调用可以在当前 Worker 完成。等待 I/O 时，运行时保存执行位置，让 Worker 先处理其他消息。',
            en: 'A message can spend time in the mailbox, in its handler and waiting for I/O. If the target Actor is idle and has no earlier messages, an eligible short local call can finish on the caller’s worker. When I/O suspends a handler, the runtime saves its position and frees the worker to process other messages.'
        },
        sources: [
            { key: 'optimization', label: { zh: '邮箱与调度优化', en: 'Mailbox and scheduling optimizations' } },
            { key: 'io-design', label: { zh: 'I/O 等待与恢复', en: 'I/O suspension and resumption' } }
        ]
    },
    {
        id: 'resumable-jit-measurement',
        group: 'performance',
        title: { zh: '可恢复 JIT 的预热收益与首次编译成本', en: 'Resumable JIT latency after warm-up and at first compilation' },
        summary: {
            zh: '2026-11-26 的历史 A/B 在 Windows、Ryzen 9 7950X 上交替运行两个 Release 构建。每请求做 8,192 次整数迭代，每片 256 步，同一时刻只有一个在途请求。预热后，完整 Actor 请求的中位延迟从 213.53 降至 164.15 µs。同一 Handler 从 MIR 首次生成机器码的时间从 8.20 增至 9.83 ms。',
            en: 'A historical A/B on 26 Nov 2026 alternated two Release builds on Windows with a Ryzen 9 7950X. Each request ran 8,192 integer iterations in 256-step slices, with one request in flight. Median latency for the full Actor request fell from 213.53 to 164.15 µs after warm-up. Generating machine code from the same handler’s MIR for the first time rose from 8.20 to 9.83 ms.'
        },
        sources: [
            { key: 'jit-report', label: { zh: 'JIT 分层实测与原始样本', en: 'JIT measurements and raw samples' } }
        ]
    },
    {
        id: 'ordered-set-measurement',
        group: 'performance',
        title: { zh: '键分区对有序表读写的影响', en: 'How key-range partitioning affects an ordered table' },
        summary: {
            zh: '2026-12-02 的历史 A/B 在 Windows 11、Ryzen 9 7950X 上交替运行两个 Release 构建，取三轮中位数。8 个原生工作者直接更新 1,000 万行 OrderedSet 的互不重叠键区间，吞吐从 356 万升至 2,453 万行/秒。100 万行、单工作者删除的吞吐从 1,727 万降至 1,686 万行/秒。业务 Handler 的消息和编解码开销需另测。',
            en: 'A historical A/B on 2 Dec 2026 alternated two Release builds on Windows 11 with a Ryzen 9 7950X, taking medians across three runs. Eight native workers updated disjoint key ranges in a 10-million-row OrderedSet. Throughput rose from 3.56 to 24.53 million rows/s. With one worker deleting 1 million rows, throughput fell from 17.27 to 16.86 million rows/s. Messaging and encoding costs in a Cel handler require a separate measurement.'
        },
        sources: [
            { key: 'table-report', label: { zh: 'OrderedSet 测量边界与逐轮数据', en: 'OrderedSet methodology and per-run data' } }
        ]
    },
    {
        id: 'reproduce-benchmarks',
        group: 'performance',
        title: { zh: '怎样复测自己的工作负载？', en: 'How can I reproduce a benchmark for my workload?' },
        summary: {
            zh: '从 Actor、共享表或定时器套件选取与应用相近的场景。记录提交、机器、实际后端、Worker 数和预热条件，在同一台机器交替运行两个构建，保留逐轮样本。衡量消息服务时，同时记录处理完成的吞吐和排队 P99，并说明计时是否包含网络。',
            en: 'Choose an Actor, table or timer workload that resembles your application. Record the commit, machine, actual backend, worker count and warm-up conditions. Alternate the builds on one machine and retain each run’s samples. For a messaging service, report completed requests per second and P99 queue time, and state whether the timing includes the network.'
        },
        sources: [
            { key: 'validation', label: { zh: '测试与性能验收', en: 'Validation and measurement' } },
            { key: 'benchmarks', label: { zh: '基准命令、环境与采样', en: 'Benchmark commands, environment and sampling' } }
        ]
    }
];

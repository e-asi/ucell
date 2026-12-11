"use strict";
(() => {
    const tr = (zh, en) => ({ zh, en });
    const workshops = {
        "clock.cer": {
            title: tr("延迟为零，何时算到期？", "When is a zero-delay task due?"),
            challenge: tr("保持提交时刻为 1000，把延迟改成 0。先写下这三行的预测输出，再运行。两次比较分别用了哪个时刻？", "Keep the submission time at 1000 and set the delay to 0. Predict all three lines before running. Which instant does each comparison use?"),
            explanation: tr("输出为 1000、true、true。第一次查询就在提交时刻，等号使它立即到期。最后一行仍用字面量 1250 查询，修改延迟只会改变比较右边的截止时刻。", "The lines are 1000, true and true. The first check runs at submission time, and equality makes the task due immediately. The last check still uses the literal 1250. Changing the delay changes the deadline on the right of each comparison."),
            reading: "shell", link: tr("在 Shell 里重做这组计算", "Repeat the calculation in the shell")
        },
        "deadline.cer": {
            title: tr("打印的值和返回的值分别给谁？", "Who receives the printed value and the return value?"),
            challenge: tr("只把打印语句的参数改成数字 42。预测编辑器中的输出与返回值，再核对结果。如果调用方只关心任务是否到期，应当读取哪一个？", "Change only the argument of the print call to 42. Predict the output and the return value separately. Which one should a caller use to decide whether to run the task?"),
            explanation: tr("程序打印 42，仍返回 true。截止时刻保存在 due_ms 中，最后一行继续用它做布尔判断。调用方可以直接使用 bool，命令行的 --json 报告则分别保留 stdout 和 result。", "The program prints 42 and returns true. The deadline stays in due_ms, which the last line uses in its comparison. A caller can use the bool directly. A CLI report with --json records stdout and result separately."),
            reading: "cli", link: tr("查看 CLI 执行报告", "Read the CLI execution report")
        },
        "task_list.cer": {
            title: tr("到期的任务会自动排序吗？", "In what order are due tasks returned?"),
            challenge: tr("把登记任务 3 的整行移到任务 1 之前。保持三项的截止时刻和查询时刻不变。先按循环的每一步写下 ids，再运行核对。", "Move the entire line that appends task 3 above the line for task 1. Keep every deadline and the query time. Trace ids after each turn of the loop, then run it."),
            explanation: tr("遍历从任务 3 开始，ids 先变为 [3]，再变为 [3, 1]。跳过任务 2 后返回 [3, 1]。截止时刻决定成员资格，返回顺序取决于向量中任务的先后。", "Task 3 is visited first, so ids becomes [3], then [3, 1]. Skipping task 2 leaves [3, 1]. The deadline determines membership. Position in the input vector determines order."),
            reading: "language-reference", link: tr("查阅向量与循环的写法", "Look up collections and loops")
        },
        "task_scheduler.cer": {
            title: tr("两个 Scheduler 会看到同一批任务吗？", "Do two schedulers see the same tasks?"),
            challenge: tr("在原来的三次登记之后，用 other = spawn(Scheduler) 创建第二个实例，把 Ready(1250) 发给 other。读取结果后关闭两个实例。还会得到 [1, 3] 吗？", "After the three registrations, create a second instance with other = spawn(Scheduler). Send Ready(1250) to other. Stop both instances after reading the result. Do you still get [1, 3]?"),
            explanation: tr("查询得到 []。spawn 为新实例初始化空任务向量，而三条 Schedule 都发给了第一个引用。即使两个实例使用同一种消息，也要保存登记时的 Actor 引用才能查回对应的状态。", "The query returns []. The new instance starts with an empty task vector. All three Schedule calls went to the first reference. Both instances accept the same message type, so keep the reference that received the registrations to query that state."),
            reading: "ownership", link: tr("阅读 Actor 私有状态与数据所有权", "Read about actor-private state and ownership")
        },
        "alarm.cer": {
            title: tr("怎样区分两次同名任务的投递？", "How can you cancel one of two deliveries for the same task?"),
            challenge: tr("把第二次 Schedule 的任务编号也改成 1，保留 60000 毫秒的延迟。用它返回的 timer_id 取消，预测 Fired() 里会有几个 1，再解释两次 Cancel 的布尔结果。", "Change the second Schedule call to task ID 1 as well. Keep its 60000 ms delay and cancel the timer_id it returns. Predict how many times 1 appears in Fired(), and explain both Cancel results."),
            explanation: tr("Fired() 里只有一个 1。每次安排投递都有自己的定时器编号。第一次 Cancel 移除了较晚的投递，返回 true；用同一编号再次取消返回 false。较早的投递仍会向邮箱发送 Fire(1)。", "Fired() contains one 1. Each scheduled delivery has its own timer ID. The first Cancel removes the later delivery and returns true. Reusing that ID returns false. The earlier timer still delivers Fire(1) to the mailbox."),
            reading: "actor-guide", link: tr("查阅消息、定时器与实例生命周期", "Read about messages, timers and actor lifetimes")
        },
        "task_outcome.cer": {
            title: tr("一次重试是决定，还是已经发生的动作？", "Does a retry decision actually run another attempt?"),
            challenge: tr("在 main() 里把两项都写成 describe(decide(2, 1))。如果连续评价两次同一个失败，第二次会变成 done 吗？沿着 perform、decide、describe 各走一遍。", "Make two entries in main() both call describe(decide(2, 1)). Will the second one say done? Follow the value through perform, decide and describe."),
            explanation: tr("两项都是 retry。调用者传入的 attempt 始终是 1。Retry(50) 记录建议等待的时长，真正的调度器还要保存新的尝试次数，并在下次到期时再次执行。单靠重复读取同一个决定，任务不会前进。", "Both entries say retry because both callers supplied attempt 1. Retry(50) carries a suggested delay. The scheduler must record the next attempt number and invoke the worker again when it is due. Reading the same decision twice leaves the task at its first attempt."),
            reading: "semantics", link: tr("查阅枚举、模式匹配和结果类型", "Read about enums, matching and result types")
        },
        "supervised_worker.cer": {
            title: tr("重新取得 Worker 引用后，任务账本放在哪里？", "Where should task history live across a worker restart?"),
            challenge: tr("在读取 before 之前，给 first 再发一次 Run(9)。保持替代实例上的调用次数不变。写下旧实例、刚重启的实例和执行完新任务的实例各自的计数。", "Before reading before, send one extra Run(9) to first. Keep the replacement's calls unchanged. Predict the old count, the count immediately after restart and the count after the new job."),
            explanation: tr("结果是 [2, 0, 1]。监督规格帮助 Owner 找到替代实例，新 Worker 从 state 的默认值开始。让 Owner 按任务编号保存完成记录，它就能在换 Worker 后决定要重新派发哪些任务。", "The counts are [2, 0, 1]. The supervision slot lets Owner find the replacement, whose state starts at its declared default. If Owner tracks completions by task ID, it can decide which jobs need dispatching to the new worker."),
            reading: "observer-incident", link: tr("实战：在 Observer 中排查 Worker 故障", "Investigate a worker failure in Observer")
        },
        "snapshot_version.cer": {
            title: tr("版本号 1 和字符串“1”能互换吗？", "Can a string stand in for version number 1?"),
            challenge: tr("把快照里的数字 1 改成 JSON 字符串，保持整个 JSON 合法。再试着删掉 version 字段。沿着 json:get、json:as_u64、case version 检查两条路径在哪里会合。", "Change the numeric 1 in the snapshot to a JSON string, keeping the JSON valid. Then try omitting version. Trace json:get, json:as_u64 and case version. Where do the two paths meet?"),
            explanation: tr("字段缺失时 get 返回 None。字段存在但类型为字符串时，as_u64 返回 None。两条路径最终都进入版本检查的兜底分支，返回同一个错误。想给运维区分原因，可以在读取字段和检查类型时分别构造错误。", "A missing field makes get return None. A present string makes as_u64 return None. Both reach the fallback branch of the version check and return the same error. To distinguish them in a diagnostic, return separate errors at lookup and type conversion."),
            reading: "stdlib-conventions", link: tr("查阅 Option 与 Result 的使用约定", "Look up Option and Result conventions")
        },
        "request.cer": {
            title: tr("请求在哪一层被拒绝？", "At which layer does a request fail?"),
            challenge: tr("依次给 dispatch 传入内容为 [、{}、以及 op 为数字的 JSON 对象的字节串。先判断每次能否走到操作分派，再比较三个错误。", "Give dispatch three payloads in turn: a lone opening square bracket, an empty JSON object, and an object with a numeric op. Predict which ones reach operation dispatch, then compare the errors."),
            explanation: tr("单独的左方括号可以解码为 UTF-8，但 JSON 文档未结束，json:parse 后的 ? 会提前返回解析错误。另两份正文都能解析。缺少 op 或 op 类型错误都会落入最后的分支，返回 unknown operation。", "The lone bracket decodes as UTF-8 but starts an unfinished JSON array. The ? after json:parse returns the parser error early. Both other documents parse. Missing op and a non-string op both reach the final branch and return unknown operation."),
            reading: "network-guide", link: tr("阅读网络服务的消息边界与错误处理", "Read about network framing and error handling")
        },
        "boundary_test.cer": {
            title: tr("两条测试都通过，规则就写对了吗？", "Can a wrong rule pass both tests?"),
            challenge: tr("把 >= 改成 ==。先运行原有两条断言，再在结尾补一条断言，要求 1251 查询 1250 时也应到期。比较两轮结果，最后恢复 >=。", "Replace >= with ==. Run the original two assertions. Then add one requiring a query at 1251 for a deadline of 1250 to be due. Compare the runs, then restore >=."),
            explanation: tr("提前一毫秒和恰好到期都满足原有测试。新增的查询落在截止时刻之后，== 会漏掉逾期任务。三个固定输入分别覆盖界限之前、界限本身和界限之后，无需等待真实时钟。", "The original tests cover an early query and an exact match, so they both pass. The added query falls after the deadline, where == misses an overdue task. Three fixed inputs cover before, at and after the boundary without waiting for a clock."),
            reading: "project-test-drive", link: tr("实战：把边界用例写入项目测试", "Put boundary cases into a project test suite")
        },
        "package_entry.cer": {
            title: tr("收到陌生命令，应该怎样结束？", "What happens when the command is unknown?"),
            challenge: tr("下载这个单文件练习，用 cel run package_entry.cer --json -- pause 启动它。对照不带参数的执行，检查 result 中的分支。再看 main() 在两次运行中取命令的位置。", "Download this single-file exercise and run cel run package_entry.cer --json -- pause. Compare its result variant with a run that has no command-line arguments. Trace where main() gets its command on each run."),
            explanation: tr("不带参数时 args 为空，入口使用 seed 并返回 Ok(\"pending\")。传入 pause 后，入口读取 args[0]，由 entry 的兜底分支返回 Err(\"expected seed or resume\")。测试交付制品时可以保留这一对输入，同时检查默认行为与错误分支。", "With empty args, the entry picks seed and returns Ok(\"pending\"). With pause, it reads args[0] and reaches the fallback in entry, which returns Err(\"expected seed or resume\"). Use both inputs when testing the packaged program to cover its default and error paths."),
            reading: "deploy-guide", link: tr("查阅脚本包的构建与运行方式", "Look up script packaging and execution")
        }
    };
    window.CelGuideWorkshop = (lang, file, article) => {
        const item = workshops[file];
        if (!item)
            return;
        const section = document.createElement("section");
        section.className = "guide-workshop";
        const heading = document.createElement("h2");
        heading.textContent = item.title[lang];
        const challenge = document.createElement("p");
        challenge.className = "guide-prose";
        challenge.textContent = item.challenge[lang];
        const solution = document.createElement("details");
        solution.className = "guide-expected";
        const summary = document.createElement("summary");
        summary.textContent = lang === "zh" ? "核对推导" : "Check your reasoning";
        const explanation = document.createElement("p");
        explanation.className = "guide-prose";
        explanation.textContent = item.explanation[lang];
        solution.append(summary, explanation);
        const reading = document.createElement("a");
        reading.className = "text-link";
        reading.href = "#/" + lang + "/docs/read/" + item.reading;
        reading.textContent = item.link[lang] + " →";
        section.append(heading, challenge, solution, reading);
        article.append(section);
    };
})();

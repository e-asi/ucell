# 用 Shell 算出到期时间

假设现在是时间线上的第 1000 毫秒。任务要等 250 毫秒才能运行，所以到期时刻是第 1250 毫秒。我们先在 Cel Shell 里写出这条规则。

## 算出一项任务何时到期

启动 `cel shell`，逐行输入以下内容。每条提交末尾的点都要输入。

```cer
now_ms = 1000.
delay_ms = 250.
due_ms = now_ms + delay_ms.
due_ms.
now_ms >= due_ms.
now_ms = 1250.
now_ms >= due_ms.
quit().
```

三条查询依次输出下面的值。

```text
1250
false
true
```

首次给 `now_ms` 赋值，Shell 保存这个名字和它的值。下次输入还可以用它。`due_ms` 保存了计算结果，因此更新 `now_ms` 模拟时间前进时，到期时刻仍是 1250。

**到达截止时刻，就算到期。** 用 `>=` 写出这条规则，时钟刚好走到 1250 时，结果已经是 `true`。如果忘了行末的点，Shell 会继续等你完成提交。

## 用文件重放这次会话

[下载完整 Shell 输入](examples/deadline.txt)，然后在 Windows PowerShell 中从仓库根目录重放这次会话。

```powershell
Get-Content -Raw docs/tutorial/examples/deadline.txt | cel shell
```

输出同样是 `1250`、`false`、`true`。修改输入文件就能用同一条命令重做练习。

## 练习

把第二次给 `now_ms` 赋的值从 1250 改成 **1249**，再运行一次。最后一次比较应得到 `false`。改成 **1251** 后应得到 `true`。

[课程目录](README.md) · [下一课 · 写第一个 .cer 程序](02-first-program.md) · [查阅 Shell 手册](../guide/Shell.md)

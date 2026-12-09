# 工程档案

这里保存历史计划、审计、架构决策和测量证据。文档中用到的指令、默认值、语义和验收状态对应记录的版本。当前用法和设计从[文档总入口](../README.md)查阅。

| 主题 | 历史资料 |
| --- | --- |
| 路线图与计划 | [开发路线图](开发路线图.md) · [下一阶段需求规划](下一阶段需求规划.md) · [后续开发计划](后续开发计划书.md) · [后续开发计划 2](后续开发计划书2.md) · [总实施计划](UCell_Master_Execution_Plan.md) |
| 工程命名与包设计 | [工程及制品方案](Ucel_05_Naming_Project_and_Artifact_Implementation_Spec.md) · [命名与制品设计稿](<Cel_05_Final_Naming_Project_and_Artifact_Implementation_Spec (1).md>) |
| 编译、运行时及内存计划 | [运行时性能](UCell_01_Runtime_Performance_Execution_Plan.md) · [语言与编译器](UCell_02_Language_Compiler_Execution_Plan.md) · [内存管理](UCell_03_No_GC_Memory_Management_Execution_Plan.md) · [底层架构与性能验证](UCell_底层架构重构与前置性能验证计划_20261204.md) |
| 审计与性能报告 | [全仓审计计划](UCell_04_Full_Repository_Audit_and_Execution_Plan_v1.1.md) · [架构与性能审核](UCell_全项目架构与性能审核报告_20261202_v2.md) · [功能与性能复核](UCell_功能与性能实机复核_20261202.md) · [表容量与 Actor 复核](UCell_共享表容量与Actor性能复核_20261202.md) · [百万定时器复核](UCell_百万定时器专项复核.md) · [HTML 报告](ucell_2026_12_04.html) |
| 早期架构决策 | [运行时原型](../architecture/架构决策-0001-运行时原型.md) · [执行分层与值表示](../architecture/架构决策-0002-执行分层与值表示.md) · [挂起期 Actor 契约](../architecture/ADR-014-挂起期Actor可用性契约.md) |
| 逐项实现记录 | [编译器](../architecture/compiler/) · [运行时](../architecture/runtime/) · [网络](../architecture/network/) · [服务](../architecture/services/) · [发布](../architecture/release/) · [基础设施归档](../基础设施实现/README.md) |
| 语言阶段记录 | [语法审计](../language/语法审计.md) · [近期语法变更](../language/语法待办.md) · [原 Shared 载荷设计](../language/泛型Shared载荷.md) · [旧版数据所有权和 GC](旧版-Actor数据所有权与回收.md) |

早期工程记录中的证据文件名可用于查阅对应提交。当前功能回归与样例运行入口见[验收手册](../validation/README.md)。

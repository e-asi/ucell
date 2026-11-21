# 引导阶段 Actor 的稳定 ID

状态字段与消息处理器都要求显式、唯一、非零的 ID。

    actor Player {
      state { @id(1) gold: i64 = 0 }
      on @id(1) Deposit(amount: i64) -> i64 {
        state.gold += amount;
        return state.gold;
      }
    }

当前实验性的规范消息信封是一个 Record，字段 0 存放 `Value::U64(handler ID)`，按位置的实参放在字段 1..N。例如：`Record({0: U64(1), 1: I64(50)})`。

已发布的 ID 绝不能回收复用。状态 ID 顺序不来自源码行顺序。`actor-check-upgrade` 命令会检查状态身份与旧消息处理器签名的连续性；它尚未实现最终的版本化独立消息通信 schema。

状态类型身份是 `"ucell.Actor.type_id.v1\0" || UTF8(module) || 0 || UTF8(actor-name)` 的 SHA256，截断为前 16 个小端字节。该算法、信封与 ABI 均为暂行，等待冻结的互操作规范。

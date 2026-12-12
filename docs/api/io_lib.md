# 模块 `io_lib`

格式化 Cel 数据，返回可继续拼接、记录或传输的 UTF-8 字符串。

## 导出函数

### `io_lib:format/2`

```cer
format<A>(pattern: String, args: A): String
```

依次消费参数。~p 显示结构，~P 额外接受深度，~s 输出文本，~B 输出十进制整数。
~n 换行，~~ 输出波浪号。参数数量或类型不匹配时报告格式错误。

### `io_lib:format/1`

```cer
format(pattern: String): String
```

格式化只有普通文本、~~ 和 ~n 的模板。

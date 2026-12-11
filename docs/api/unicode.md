# 模块 `unicode`

Unicode 文本规范化。输入为 UTF-8 String，输出为 UTF-8 Binary。

## 导出函数

### `unicode:characters_to_nfc_binary/1`

```cer
characters_to_nfc_binary(text: String): Binary
```

将规范等价序列尽可能组合为预组字符。

### `unicode:characters_to_nfd_binary/1`

```cer
characters_to_nfd_binary(text: String): Binary
```

规范分解并重新排列组合标记。

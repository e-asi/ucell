# 模块 `crypto`

仿 Erlang `crypto` 的哈希、HMAC 与常量时间比较模块。

## 导出类型

### `struct HashState`

```cer
struct HashState { state: Binary }
```

固定大小的增量摘要状态。clone 可从同一前缀开始计算不同摘要。

## 导出函数

### `crypto:hash/2`

```cer
hash(algo: String, data: Binary): Result<Binary, String>
```

计算摘要（支持 `"sha256"` / `"sha384"` / `"sha512"` / `"sha1"`），对应 Erlang `crypto:hash/2`。

### `crypto:mac/3`

```cer
mac(algo: String, key: Binary, data: Binary): Result<Binary, String>
```

计算 HMAC（支持 `"sha256"` / `"sha384"` / `"sha512"` / `"sha1"` 及 `hmac_*` 前缀），对应 Erlang `crypto:mac/3`。

### `crypto:hmac/3`

```cer
hmac(algo: String, key: Binary, data: Binary): Result<Binary, String>
```

`mac/3` 别名，兼容 Erlang 历史 `crypto:hmac/3`。

### `crypto:hash_equals/2`

```cer
hash_equals(a: Binary, b: Binary): bool
```

常量时间字节串比较，防止时序侧信道攻击，对应 Erlang `crypto:hash_equals/2`。

### `crypto:sha256/1`

```cer
sha256(data: Binary): Result<Binary, String>
```

SHA-256 便捷函数。

### `crypto:sha384/1`

```cer
sha384(data: Binary): Result<Binary, String>
```

SHA-384 便捷函数。

### `crypto:sha512/1`

```cer
sha512(data: Binary): Result<Binary, String>
```

SHA-512 便捷函数。

### `crypto:hmac_sha256/2`

```cer
hmac_sha256(key: Binary, data: Binary): Result<Binary, String>
```

HMAC-SHA256 便捷函数。

### `crypto:crypto_one_time_aead_encrypt/5`

```cer
crypto_one_time_aead_encrypt(cipher: String, key: Binary, iv: Binary, plaintext: Binary, aad: Binary): Result<{Binary, Binary}, String>
```

AEAD 认证加密（支持 `"aes_128_gcm"` / `"aes_256_gcm"` / `"chacha20_poly1305"`），
返回 `{密文, 16字节认证标签}`，对应 Erlang `crypto:crypto_one_time_aead/6`。

### `crypto:crypto_one_time_aead_decrypt/6`

```cer
crypto_one_time_aead_decrypt(cipher: String, key: Binary, iv: Binary, ciphertext: Binary, aad: Binary, tag: Binary): Result<Binary, String>
```

AEAD 认证解密，标签校验失败返回 `Err`，对应 Erlang `crypto:crypto_one_time_aead/7`。

### `crypto:aes_256_gcm_encrypt/4`

```cer
aes_256_gcm_encrypt(key: Binary, iv: Binary, plaintext: Binary, aad: Binary): Result<{Binary, Binary}, String>
```

AES-256-GCM 加密便捷函数（32 字节密钥，12 字节 IV）。

### `crypto:aes_256_gcm_decrypt/5`

```cer
aes_256_gcm_decrypt(key: Binary, iv: Binary, ciphertext: Binary, aad: Binary, tag: Binary): Result<Binary, String>
```

AES-256-GCM 解密便捷函数。

### `crypto:aes_128_gcm_encrypt/4`

```cer
aes_128_gcm_encrypt(key: Binary, iv: Binary, plaintext: Binary, aad: Binary): Result<{Binary, Binary}, String>
```

AES-128-GCM 加密便捷函数（16 字节密钥，12 字节 IV）。

### `crypto:aes_128_gcm_decrypt/5`

```cer
aes_128_gcm_decrypt(key: Binary, iv: Binary, ciphertext: Binary, aad: Binary, tag: Binary): Result<Binary, String>
```

AES-128-GCM 解密便捷函数。

### `crypto:chacha20_poly1305_encrypt/4`

```cer
chacha20_poly1305_encrypt(key: Binary, iv: Binary, plaintext: Binary, aad: Binary): Result<{Binary, Binary}, String>
```

ChaCha20-Poly1305 加密便捷函数（32 字节密钥，12 字节 IV）。

### `crypto:chacha20_poly1305_decrypt/5`

```cer
chacha20_poly1305_decrypt(key: Binary, iv: Binary, ciphertext: Binary, aad: Binary, tag: Binary): Result<Binary, String>
```

ChaCha20-Poly1305 解密便捷函数。

### `crypto:pbkdf2_hmac/5`

```cer
pbkdf2_hmac(algo: String, password: Binary, salt: Binary, iterations: u64, key_len: u64): Result<Binary, String>
```

PBKDF2-HMAC 密钥派生（要求正迭代次数与正输出长度），对应 Erlang `crypto:pbkdf2_hmac/5`。

### `crypto:strong_rand_bytes/1`

```cer
strong_rand_bytes(count: u64): Result<Binary, String>
```

从操作系统密码学随机源取得 count 字节，受宿主单次 I/O 字节上限约束。

### `crypto:hash_init/1`

```cer
hash_init(algorithm: String): Result<HashState, String>
```

初始化与 hash/2 相同算法的状态，无需保存输入数据。

### `crypto:hash_update/2`

```cer
hash_update(state: HashState, data: Binary): Result<HashState, String>
```

合入下一段字节并返回新状态，空段保留原摘要。

### `crypto:hash_final/1`

```cer
hash_final(state: HashState): Result<Binary, String>
```

生成与一次性 hash/2 相同的摘要。

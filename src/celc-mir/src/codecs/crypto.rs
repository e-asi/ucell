//! Bounded cryptographic hashing, HMAC, and constant-time comparison primitives
//! aligned with Erlang `crypto`.
use super::MAX_BYTES;
use crate::sum_layout::Value;
use hmac::{Hmac, Mac};
use ring::aead::{self, Aad, LessSafeKey, Nonce, UnboundKey, NONCE_LEN};
use ring::pbkdf2;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha384, Sha512};
use std::num::NonZeroU32;

type Result<T> = std::result::Result<T, String>;

pub fn hash(algo: &str, data: &[u8]) -> Result<Vec<u8>> {
    if data.len() > MAX_BYTES {
        return Err("binary exceeds codec byte limit".into());
    }
    match algo {
        "sha256" => Ok(Sha256::digest(data).to_vec()),
        "sha384" => Ok(Sha384::digest(data).to_vec()),
        "sha512" => Ok(Sha512::digest(data).to_vec()),
        "sha1" => Ok(Sha1::digest(data).to_vec()),
        _ => Err(format!("unsupported crypto hash algorithm '{algo}'")),
    }
}

pub fn mac(algo: &str, key: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    if key.len() > MAX_BYTES || data.len() > MAX_BYTES {
        return Err("binary exceeds codec byte limit".into());
    }
    match algo {
        "sha256" | "hmac_sha256" => {
            let mut m = Hmac::<Sha256>::new_from_slice(key)
                .map_err(|_| "invalid HMAC key".to_string())?;
            m.update(data);
            Ok(m.finalize().into_bytes().to_vec())
        }
        "sha384" | "hmac_sha384" => {
            let mut m = Hmac::<Sha384>::new_from_slice(key)
                .map_err(|_| "invalid HMAC key".to_string())?;
            m.update(data);
            Ok(m.finalize().into_bytes().to_vec())
        }
        "sha512" | "hmac_sha512" => {
            let mut m = Hmac::<Sha512>::new_from_slice(key)
                .map_err(|_| "invalid HMAC key".to_string())?;
            m.update(data);
            Ok(m.finalize().into_bytes().to_vec())
        }
        "sha1" | "hmac_sha1" => {
            let mut m = Hmac::<Sha1>::new_from_slice(key)
                .map_err(|_| "invalid HMAC key".to_string())?;
            m.update(data);
            Ok(m.finalize().into_bytes().to_vec())
        }
        _ => Err(format!("unsupported crypto mac algorithm '{algo}'")),
    }
}

/// Constant-time byte slice equality (aligns with Erlang `crypto:hash_equals/2`).
pub fn hash_equals(a: &[u8], b: &[u8]) -> Result<bool> {
    if a.len() > MAX_BYTES || b.len() > MAX_BYTES {
        return Err("binary exceeds codec byte limit".into());
    }
    if a.len() != b.len() {
        return Ok(false);
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    Ok(diff == 0)
}

fn aead_algorithm(cipher: &str) -> Result<&'static aead::Algorithm> {
    match cipher {
        "aes_128_gcm" => Ok(&aead::AES_128_GCM),
        "aes_256_gcm" => Ok(&aead::AES_256_GCM),
        "chacha20_poly1305" => Ok(&aead::CHACHA20_POLY1305),
        _ => Err(format!("unsupported AEAD cipher '{cipher}'")),
    }
}

/// Authenticated encryption aligned with Erlang `crypto:crypto_one_time_aead/6`.
/// Returns `{ciphertext, tag}`.
pub fn aead_encrypt(
    cipher: &str,
    key: &[u8],
    iv: &[u8],
    plaintext: &[u8],
    aad: &[u8],
) -> Result<Value> {
    if key.len() > 64 || plaintext.len() > MAX_BYTES || aad.len() > MAX_BYTES {
        return Err("binary exceeds limit".into());
    }
    let alg = aead_algorithm(cipher)?;
    if key.len() != alg.key_len() {
        return Err(format!("invalid key length {} for {cipher} (expected {})", key.len(), alg.key_len()));
    }
    if iv.len() != NONCE_LEN {
        return Err(format!("invalid iv length {} (expected {NONCE_LEN})", iv.len()));
    }
    let unbound = UnboundKey::new(alg, key).map_err(|_| "invalid AEAD key".to_string())?;
    let sealing_key = LessSafeKey::new(unbound);
    let nonce = Nonce::try_assume_unique_for_key(iv).map_err(|_| "invalid AEAD nonce".to_string())?;
    let mut buf = plaintext.to_vec();
    let tag = sealing_key
        .seal_in_place_separate_tag(nonce, Aad::from(aad), &mut buf)
        .map_err(|_| "AEAD encryption failed".to_string())?;
    Ok(Value::Record(vec![Value::Bytes(buf.into()), Value::Bytes(tag.as_ref().to_vec().into())]))
}

/// Authenticated decryption aligned with Erlang `crypto:crypto_one_time_aead/7`.
pub fn aead_decrypt(
    cipher: &str,
    key: &[u8],
    iv: &[u8],
    ciphertext: &[u8],
    aad: &[u8],
    tag: &[u8],
) -> Result<Vec<u8>> {
    if key.len() > 64 || ciphertext.len() > MAX_BYTES || aad.len() > MAX_BYTES {
        return Err("binary exceeds limit".into());
    }
    let alg = aead_algorithm(cipher)?;
    if key.len() != alg.key_len() {
        return Err(format!("invalid key length {} for {cipher} (expected {})", key.len(), alg.key_len()));
    }
    if iv.len() != NONCE_LEN {
        return Err(format!("invalid iv length {} (expected {NONCE_LEN})", iv.len()));
    }
    if tag.len() != alg.tag_len() {
        return Err(format!("invalid tag length {} (expected {})", tag.len(), alg.tag_len()));
    }
    let unbound = UnboundKey::new(alg, key).map_err(|_| "invalid AEAD key".to_string())?;
    let opening_key = LessSafeKey::new(unbound);
    let nonce = Nonce::try_assume_unique_for_key(iv).map_err(|_| "invalid AEAD nonce".to_string())?;
    let mut buf = Vec::with_capacity(ciphertext.len() + tag.len());
    buf.extend_from_slice(ciphertext);
    buf.extend_from_slice(tag);
    let plain = opening_key
        .open_in_place(nonce, Aad::from(aad), &mut buf)
        .map_err(|_| "AEAD authentication failed".to_string())?;
    Ok(plain.to_vec())
}

const MAX_PBKDF2_ITERS: u64 = 200_000;
const MAX_PBKDF2_KEY_LEN: u64 = 1024;

/// Bounded PBKDF2-HMAC key derivation aligned with Erlang `crypto:pbkdf2_hmac/5`.
pub fn pbkdf2_hmac(
    algo: &str,
    password: &[u8],
    salt: &[u8],
    iterations: u64,
    key_len: u64,
) -> Result<Vec<u8>> {
    if password.len() > MAX_BYTES || salt.len() > MAX_BYTES {
        return Err("binary exceeds codec byte limit".into());
    }
    if iterations == 0 || iterations > MAX_PBKDF2_ITERS {
        return Err(format!("pbkdf2 iterations must be in 1..={MAX_PBKDF2_ITERS}"));
    }
    if key_len == 0 || key_len > MAX_PBKDF2_KEY_LEN {
        return Err(format!("pbkdf2 key_len must be in 1..={MAX_PBKDF2_KEY_LEN}"));
    }
    let alg = match algo {
        "sha256" => pbkdf2::PBKDF2_HMAC_SHA256,
        "sha384" => pbkdf2::PBKDF2_HMAC_SHA384,
        "sha512" => pbkdf2::PBKDF2_HMAC_SHA512,
        "sha1" => pbkdf2::PBKDF2_HMAC_SHA1,
        _ => return Err(format!("unsupported pbkdf2 algorithm '{algo}'")),
    };
    let iters = NonZeroU32::new(iterations as u32).ok_or("invalid pbkdf2 iterations")?;
    let mut out = vec![0u8; key_len as usize];
    pbkdf2::derive(alg, iters, salt, password, &mut out);
    Ok(out)
}

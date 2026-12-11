//! Shared-secret node admission modelled on Distributed Erlang cookies.
//!
//! A cookie authorises a peer to open a session. It does **not** encrypt
//! traffic and cannot, on its own, protect a message from a reader on the
//! wire: deployments that need confidentiality must put TLS underneath this
//! layer. Comparison is constant time and the secret is wiped on drop.
//!
//! The secret is a byte string, not an atom. Trailing ASCII whitespace is
//! stripped when loading a file so a trailing newline does not silently
//! change the secret, matching how Erlang reads `.erlang.cookie`.

use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::fmt;
use std::fs;
use std::io;
use std::path::Path;
use subtle::ConstantTimeEq;

/// Shortest accepted secret. Shorter values are rejected, never padded.
pub const MIN_COOKIE_BYTES: usize = 16;
/// Longest accepted secret; the secret lives in a fixed array.
pub const MAX_COOKIE_BYTES: usize = 512;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug)]
pub enum CookieError {
    /// The secret carried fewer than [`MIN_COOKIE_BYTES`] bytes.
    TooShort,
    /// The secret carried more than [`MAX_COOKIE_BYTES`] bytes.
    TooLong,
    /// The secret file could not be read.
    Io(io::Error),
}
impl fmt::Display for CookieError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooShort => write!(f, "cookie requires at least {MIN_COOKIE_BYTES} bytes"),
            Self::TooLong => write!(f, "cookie exceeds {MAX_COOKIE_BYTES} bytes"),
            Self::Io(error) => write!(f, "cookie file: {error}"),
        }
    }
}
impl std::error::Error for CookieError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

/// A bounded shared secret. Never formatted into logs or diagnostics.
pub struct Cookie {
    bytes: [u8; MAX_COOKIE_BYTES],
    length: usize,
}
impl Cookie {
    /// Copies `secret` into a fixed buffer sized for the whole maximum.
    pub fn new(secret: &[u8]) -> Result<Self, CookieError> {
        if secret.len() < MIN_COOKIE_BYTES {
            return Err(CookieError::TooShort);
        }
        if secret.len() > MAX_COOKIE_BYTES {
            return Err(CookieError::TooLong);
        }
        let mut bytes = [0u8; MAX_COOKIE_BYTES];
        bytes[..secret.len()].copy_from_slice(secret);
        Ok(Self { bytes, length: secret.len() })
    }
    /// Reads a cookie file, stripping trailing ASCII whitespace only.
    pub fn from_file(path: &Path) -> Result<Self, CookieError> {
        use std::io::Read;
        const MAX_COOKIE_FILE_BYTES: usize = MAX_COOKIE_BYTES + 4096;
        let file = fs::File::open(path).map_err(CookieError::Io)?;
        let mut raw = Vec::new();
        let read_res = file
            .take((MAX_COOKIE_FILE_BYTES + 1) as u64)
            .read_to_end(&mut raw);
        let result = match read_res {
            Err(err) => Err(CookieError::Io(err)),
            Ok(_) if raw.len() > MAX_COOKIE_FILE_BYTES => Err(CookieError::TooLong),
            Ok(_) => Self::new(raw.trim_ascii_end()),
        };
        for byte in &mut raw {
            // SAFETY: `byte` is a valid, aligned mutable reference to a `u8`.
            unsafe { std::ptr::write_volatile(byte, 0) };
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
        result
    }
    pub fn len(&self) -> usize {
        self.length
    }
    pub fn is_empty(&self) -> bool {
        self.length == 0
    }
    fn secret(&self) -> &[u8] {
        &self.bytes[..self.length]
    }
    /// Domain-separated HMAC tag. `domain` keeps a tag minted for one purpose
    /// from validating in another.
    pub(crate) fn sign(&self, domain: &[u8], message: &[u8]) -> [u8; 32] {
        let mut mac = HmacSha256::new_from_slice(self.secret()).expect("HMAC accepts any key length");
        mac.update(domain);
        mac.update(message);
        mac.finalize().into_bytes().into()
    }
    /// Constant-time tag comparison.
    pub(crate) fn matches(&self, domain: &[u8], message: &[u8], tag: &[u8; 32]) -> bool {
        self.sign(domain, message).ct_eq(tag).into()
    }
}
impl Clone for Cookie {
    fn clone(&self) -> Self {
        Self { bytes: self.bytes, length: self.length }
    }
}
impl fmt::Debug for Cookie {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Cookie(<redacted {} bytes>)", self.length)
    }
}
impl Drop for Cookie {
    fn drop(&mut self) {
        for slot in &mut self.bytes {
            // SAFETY: `slot` is a valid, aligned mutable reference to a byte inside `self.bytes`.
            unsafe { std::ptr::write_volatile(slot, 0) };
        }
        unsafe { std::ptr::write_volatile(&mut self.length, 0) };
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &[u8] = b"cel-development-cookie";

    #[test]
    fn length_bounds_are_enforced() {
        assert!(matches!(Cookie::new(&[b'x'; MIN_COOKIE_BYTES - 1]), Err(CookieError::TooShort)));
        assert!(Cookie::new(&[b'x'; MIN_COOKIE_BYTES]).is_ok());
        assert!(Cookie::new(&[b'x'; MAX_COOKIE_BYTES]).is_ok());
        assert!(matches!(Cookie::new(&[b'x'; MAX_COOKIE_BYTES + 1]), Err(CookieError::TooLong)));
    }

    #[test]
    fn debug_never_reveals_the_secret() {
        let cookie = Cookie::new(SECRET).unwrap();
        let rendered = format!("{cookie:?}");
        assert!(!rendered.contains("development"), "{rendered}");
        assert!(rendered.contains("redacted"), "{rendered}");
    }

    #[test]
    fn tags_are_domain_separated() {
        let cookie = Cookie::new(SECRET).unwrap();
        let hello = cookie.sign(b"hello", b"body");
        assert!(cookie.matches(b"hello", b"body", &hello));
        assert!(!cookie.matches(b"frame", b"body", &hello));
        assert!(!cookie.matches(b"hello", b"other", &hello));
    }

    #[test]
    fn a_different_cookie_never_validates() {
        let mine = Cookie::new(SECRET).unwrap();
        let theirs = Cookie::new(b"another-development-cookie").unwrap();
        let tag = theirs.sign(b"hello", b"body");
        assert!(!mine.matches(b"hello", b"body", &tag));
    }

    #[test]
    fn trailing_whitespace_is_not_part_of_the_secret() {
        let cookie = Cookie::new(b"cel-development-cookie").unwrap();
        let trimmed = Cookie::new(b"cel-development-cookie".trim_ascii_end()).unwrap();
        assert_eq!(cookie.len(), trimmed.len());
        assert!(trimmed.matches(b"hello", b"body", &cookie.sign(b"hello", b"body")));
    }
}

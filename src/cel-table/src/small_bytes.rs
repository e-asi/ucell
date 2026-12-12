//! Compact byte storage with inline optimization and zero-copy `Borrow<[u8]>` lookup.

use std::borrow::{Borrow, Cow};
use std::hash::{Hash, Hasher};
use std::ops::Deref;
use std::sync::Arc;

/// Maximum byte length stored inline without any heap allocation.
/// Chosen so `size_of::<SmallBytes>() == 24` (8B discriminant + 1B len + 15B inline buffer).
pub const INLINE_CAP: usize = 15;

#[derive(Clone)]
enum Repr {
    Inline { len: u8, buf: [u8; INLINE_CAP] },
    Heap(Arc<[u8]>),
}

/// Immutable, clone-friendly byte sequence.
///
/// Payloads up to `15` bytes (covering all 8-byte `u64` keys, counters, and most short keys)
/// live inline with zero heap allocation; larger payloads share reference-counted storage via
/// `Arc<[u8]>`. Implements `Borrow<[u8]>` and delegates `Hash`/`Eq`/`Ord` to `[u8]`, enabling
/// zero-allocation point lookups in `IndexMap`, `HashMap`, and `BTreeMap`.
#[derive(Clone)]
pub struct SmallBytes(Repr);

const _: () = assert!(std::mem::size_of::<SmallBytes>() == 24);

impl SmallBytes {
    #[inline]
    pub const fn new() -> Self {
        Self(Repr::Inline {
            len: 0,
            buf: [0u8; INLINE_CAP],
        })
    }

    #[inline]
    pub fn from_slice(bytes: &[u8]) -> Self {
        let len = bytes.len();
        if len == 8 {
            let mut buf = [0u8; INLINE_CAP];
            buf[..8].copy_from_slice(bytes);
            Self(Repr::Inline { len: 8, buf })
        } else if len <= INLINE_CAP {
            let mut buf = [0u8; INLINE_CAP];
            buf[..len].copy_from_slice(bytes);
            Self(Repr::Inline {
                len: len as u8,
                buf,
            })
        } else {
            Self(Repr::Heap(Arc::from(bytes)))
        }
    }

    #[inline]
    pub fn from_vec(bytes: Vec<u8>) -> Self {
        if bytes.len() <= INLINE_CAP {
            Self::from_slice(&bytes)
        } else {
            Self(Repr::Heap(Arc::from(bytes.into_boxed_slice())))
        }
    }

    #[inline]
    pub fn from_boxed(bytes: Box<[u8]>) -> Self {
        if bytes.len() <= INLINE_CAP {
            Self::from_slice(&bytes)
        } else {
            Self(Repr::Heap(Arc::from(bytes)))
        }
    }

    #[inline]
    pub fn from_arc(bytes: Arc<[u8]>) -> Self {
        if bytes.len() <= INLINE_CAP {
            Self::from_slice(&bytes)
        } else {
            Self(Repr::Heap(bytes))
        }
    }

    #[inline]
    pub fn from_cow(bytes: Cow<'_, [u8]>) -> Self {
        match bytes {
            Cow::Borrowed(slice) => Self::from_slice(slice),
            Cow::Owned(vec) => Self::from_vec(vec),
        }
    }

    #[inline]
    pub fn as_slice(&self) -> &[u8] {
        match &self.0 {
            Repr::Inline { len, buf } => &buf[..usize::from(*len)],
            Repr::Heap(bytes) => bytes.as_ref(),
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        match &self.0 {
            Repr::Inline { len, .. } => usize::from(*len),
            Repr::Heap(bytes) => bytes.len(),
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline]
    pub fn is_inline(&self) -> bool {
        matches!(self.0, Repr::Inline { .. })
    }

    #[inline]
    pub fn as_heap_arc(&self) -> Option<&Arc<[u8]>> {
        match &self.0 {
            Repr::Inline { .. } => None,
            Repr::Heap(bytes) => Some(bytes),
        }
    }

    #[inline]
    pub fn into_heap_arc(self) -> Result<Arc<[u8]>, Self> {
        match self.0 {
            Repr::Heap(bytes) => Ok(bytes),
            Repr::Inline { .. } => Err(self),
        }
    }

    #[inline]
    pub fn to_vec(&self) -> Vec<u8> {
        self.as_slice().to_vec()
    }

    #[inline]
    pub fn into_vec(self) -> Vec<u8> {
        self.as_slice().to_vec()
    }

    #[inline]
    pub fn to_boxed(&self) -> Box<[u8]> {
        Box::from(self.as_slice())
    }

    #[inline]
    pub fn to_arc(&self) -> Arc<[u8]> {
        match &self.0 {
            Repr::Inline { len, buf } => Arc::from(&buf[..usize::from(*len)]),
            Repr::Heap(bytes) => Arc::clone(bytes),
        }
    }

    /// Overwrites this buffer in place without re-allocating if it fits inline
    /// or uniquely owns a same-length heap allocation.
    #[inline]
    pub fn try_overwrite_in_place(&mut self, bytes: &[u8]) -> bool {
        match &mut self.0 {
            Repr::Inline { len, buf } if bytes.len() <= INLINE_CAP => {
                if bytes.len() == 8 {
                    buf[..8].copy_from_slice(bytes);
                    *len = 8;
                } else {
                    buf[..bytes.len()].copy_from_slice(bytes);
                    *len = bytes.len() as u8;
                }
                true
            }
            Repr::Heap(arc) if arc.len() == bytes.len() => {
                if let Some(dest) = Arc::get_mut(arc) {
                    dest.copy_from_slice(bytes);
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }
}

impl Default for SmallBytes {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for SmallBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("SmallBytes").field(&self.as_slice()).finish()
    }
}

impl Deref for SmallBytes {
    type Target = [u8];

    #[inline]
    fn deref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl AsRef<[u8]> for SmallBytes {
    #[inline]
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl Borrow<[u8]> for SmallBytes {
    #[inline]
    fn borrow(&self) -> &[u8] {
        self.as_slice()
    }
}

impl SmallBytes {
    /// Fast equality against a byte slice with an inline 8-byte word path
    /// avoiding glibc `bcmp`/`memcmp` PLT calls on 64-bit keys.
    #[inline]
    pub fn eq_slice(&self, other: &[u8]) -> bool {
        let a = self.as_slice();
        if a.len() != other.len() {
            return false;
        }
        if a.len() == 8 {
            return u64::from_ne_bytes(a.try_into().unwrap())
                == u64::from_ne_bytes(other.try_into().unwrap());
        }
        a == other
    }

    /// Fast lexicographic comparison against a byte slice using big-endian
    /// 64-bit word comparison for the first 8 bytes (avoiding `memcmp` PLT calls).
    #[inline]
    pub fn cmp_slice(&self, other: &[u8]) -> std::cmp::Ordering {
        let a = self.as_slice();
        if a.len() >= 8 && other.len() >= 8 {
            let va = u64::from_be_bytes(a[..8].try_into().unwrap());
            let vb = u64::from_be_bytes(other[..8].try_into().unwrap());
            if va != vb {
                return va.cmp(&vb);
            }
            if a.len() == 8 && other.len() == 8 {
                return std::cmp::Ordering::Equal;
            }
            return a[8..].cmp(&other[8..]);
        }
        a.cmp(other)
    }
}

impl Eq for SmallBytes {}

impl PartialEq for SmallBytes {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Repr::Inline { len: 8, buf: a }, Repr::Inline { len: 8, buf: b }) => {
                u64::from_ne_bytes(a[..8].try_into().unwrap())
                    == u64::from_ne_bytes(b[..8].try_into().unwrap())
            }
            _ => self.eq_slice(other.as_slice()),
        }
    }
}

impl PartialEq<[u8]> for SmallBytes {
    #[inline]
    fn eq(&self, other: &[u8]) -> bool {
        self.eq_slice(other)
    }
}

impl PartialEq<&[u8]> for SmallBytes {
    #[inline]
    fn eq(&self, other: &&[u8]) -> bool {
        self.eq_slice(other)
    }
}

impl PartialOrd for SmallBytes {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for SmallBytes {
    #[inline]
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        match (&self.0, &other.0) {
            (Repr::Inline { len: 8, buf: a }, Repr::Inline { len: 8, buf: b }) => {
                let va = u64::from_be_bytes(a[..8].try_into().unwrap());
                let vb = u64::from_be_bytes(b[..8].try_into().unwrap());
                va.cmp(&vb)
            }
            (Repr::Inline { len: la, buf: a }, Repr::Inline { len: lb, buf: b }) => {
                let la = usize::from(*la);
                let lb = usize::from(*lb);
                if la >= 8 && lb >= 8 {
                    let va = u64::from_be_bytes(a[..8].try_into().unwrap());
                    let vb = u64::from_be_bytes(b[..8].try_into().unwrap());
                    if va != vb {
                        return va.cmp(&vb);
                    }
                    return a[8..la].cmp(&b[8..lb]);
                }
                a[..la].cmp(&b[..lb])
            }
            _ => self.cmp_slice(other.as_slice()),
        }
    }
}

impl Hash for SmallBytes {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_slice().hash(state);
    }
}

impl From<&[u8]> for SmallBytes {
    #[inline]
    fn from(value: &[u8]) -> Self {
        Self::from_slice(value)
    }
}

impl From<Vec<u8>> for SmallBytes {
    #[inline]
    fn from(value: Vec<u8>) -> Self {
        Self::from_vec(value)
    }
}

impl From<Box<[u8]>> for SmallBytes {
    #[inline]
    fn from(value: Box<[u8]>) -> Self {
        Self::from_boxed(value)
    }
}

impl From<Arc<[u8]>> for SmallBytes {
    #[inline]
    fn from(value: Arc<[u8]>) -> Self {
        Self::from_arc(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fast_hash::FastBuildHasher;
    use std::collections::{BTreeMap, HashMap};
    use std::hash::BuildHasher;

    #[test]
    fn small_bytes_size_inline_boundaries_and_borrow_lookup() {
        assert_eq!(std::mem::size_of::<SmallBytes>(), 24);

        for len in 0..=INLINE_CAP {
            let src = vec![0xA5u8; len];
            let sb = SmallBytes::from_slice(&src);
            assert!(sb.is_inline(), "len {len} should be inline");
            assert_eq!(sb.as_slice(), src.as_slice());
            assert!(sb.as_heap_arc().is_none());
        }

        for len in [16usize, 64, 1024] {
            let src = vec![0x5Au8; len];
            let sb = SmallBytes::from_slice(&src);
            assert!(!sb.is_inline(), "len {len} should be heap");
            assert_eq!(sb.as_slice(), src.as_slice());
            assert!(sb.as_heap_arc().is_some());
        }

        // Hash / Eq / Ord consistency with &[u8] via Borrow<[u8]>
        let hasher = FastBuildHasher::new();
        let mut hmap: HashMap<SmallBytes, u64, FastBuildHasher> = HashMap::with_hasher(hasher);
        let mut bmap: BTreeMap<SmallBytes, u64> = BTreeMap::new();
        for payload in [b"".as_slice(), b"k1", b"123456789012345", b"0123456789abcdef_64bytes_key_0123456789abcdef"] {
            assert_eq!(hasher.hash_one(SmallBytes::from_slice(payload)), hasher.hash_one(payload));
            hmap.insert(SmallBytes::from_slice(payload), payload.len() as u64);
            bmap.insert(SmallBytes::from_slice(payload), payload.len() as u64);
        }
        for payload in [b"".as_slice(), b"k1", b"123456789012345", b"0123456789abcdef_64bytes_key_0123456789abcdef"] {
            assert_eq!(hmap.get(payload), Some(&(payload.len() as u64)));
            assert_eq!(bmap.get(payload), Some(&(payload.len() as u64)));
        }
    }

    #[test]
    fn small_bytes_in_place_overwrite_respects_pinned_clones() {
        let mut inline = SmallBytes::from_slice(b"1234");
        let pinned_inline = inline.clone();
        assert!(inline.try_overwrite_in_place(b"abcd"));
        assert_eq!(inline.as_slice(), b"abcd");
        assert_eq!(pinned_inline.as_slice(), b"1234");

        let mut heap = SmallBytes::from_slice(b"0123456789abcdef");
        let ptr_before = heap.as_slice().as_ptr();
        assert!(heap.try_overwrite_in_place(b"fedcba9876543210"));
        assert_eq!(heap.as_slice().as_ptr(), ptr_before);
        assert_eq!(heap.as_slice(), b"fedcba9876543210");

        let pinned_heap = heap.clone();
        assert!(!heap.try_overwrite_in_place(b"0000000000000000"));
        assert_eq!(pinned_heap.as_slice(), b"fedcba9876543210");
    }
}

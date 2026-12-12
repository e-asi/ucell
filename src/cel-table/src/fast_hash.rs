//! Fast, per-table randomly seeded 64-bit keyed hasher (`wymix` multiply-fold).
//!
//! Zero external dependencies, DoS-resistant via per-table OS-randomized seeds
//! derived from `RandomState`, and ~5-8x faster than SipHash-1-3 on short byte
//! keys (8..32 bytes).

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hash, Hasher};

const K0: u64 = 0xa076_1d64_78bd_642f;
const K1: u64 = 0xe703_7ed1_a0b4_28db;
const K2: u64 = 0x8ebc_6af0_9c88_c6e3;

#[inline(always)]
fn wymix(a: u64, b: u64) -> u64 {
    let prod = u128::from(a).wrapping_mul(u128::from(b));
    (prod as u64) ^ ((prod >> 64) as u64)
}

#[inline(always)]
fn read_u64(bytes: &[u8]) -> u64 {
    u64::from_ne_bytes(bytes[..8].try_into().unwrap())
}

#[inline(always)]
fn read_u32(bytes: &[u8]) -> u64 {
    u64::from(u32::from_ne_bytes(bytes[..4].try_into().unwrap()))
}

/// Per-table randomly seeded `BuildHasher`.
#[derive(Clone, Copy, Debug)]
pub struct FastBuildHasher {
    seed0: u64,
    seed1: u64,
}

impl FastBuildHasher {
    pub fn new() -> Self {
        let r0 = RandomState::new();
        let r1 = RandomState::new();
        let seed0 = r0.hash_one(K0) ^ K0;
        let seed1 = r1.hash_one(K1) ^ K1;
        Self { seed0, seed1 }
    }

    /// Remix the map hash before selecting a shard. A fixed bit slice would
    /// also select bucket bits once individual shard maps grow large.
    #[inline(always)]
    pub(crate) fn shard_index<Q: Hash + ?Sized>(&self, key: &Q, shards: usize) -> usize {
        self.shard_from_hash(self.hash_one(key), shards)
    }

    /// Direct byte-slice hash bypassing `std::hash::Hash`'s redundant
    /// length-prefix `write_usize` round (`FastHasher::write` already mixes `len`).
    #[inline(always)]
    pub fn hash_bytes(&self, bytes: &[u8]) -> u64 {
        let mut h = self.build_hasher();
        h.write(bytes);
        h.finish()
    }

    #[inline(always)]
    pub(crate) fn shard_from_hash(&self, hash: u64, shards: usize) -> usize {
        let mixed = wymix(hash ^ self.seed1, K1) as usize;
        if shards.is_power_of_two() {
            mixed & (shards - 1)
        } else {
            mixed % shards
        }
    }
}

impl Default for FastBuildHasher {
    fn default() -> Self {
        Self::new()
    }
}

impl BuildHasher for FastBuildHasher {
    type Hasher = FastHasher;

    #[inline(always)]
    fn build_hasher(&self) -> Self::Hasher {
        FastHasher {
            state: self.seed0,
            seed1: self.seed1,
        }
    }
}

pub struct FastHasher {
    state: u64,
    seed1: u64,
}

impl Hasher for FastHasher {
    #[inline(always)]
    fn finish(&self) -> u64 {
        wymix(self.state, self.seed1 ^ K2)
    }

    #[inline(always)]
    fn write(&mut self, bytes: &[u8]) {
        let len = bytes.len();
        let (a, b) = if len >= 8 {
            if len <= 16 {
                (read_u64(bytes), read_u64(&bytes[len - 8..]))
            } else {
                let mut acc = self.state;
                let mut rest = bytes;
                while rest.len() > 16 {
                    let lo = read_u64(rest);
                    let hi = read_u64(&rest[8..]);
                    acc = wymix(acc ^ lo, self.seed1 ^ hi);
                    rest = &rest[16..];
                }
                self.state = acc;
                // `len > 16` guarantees `&bytes[len - 16..]` has 16 bytes,
                // covering all remaining 1..=16 bytes without ever indexing out of bounds.
                (read_u64(&bytes[len - 16..]), read_u64(&bytes[len - 8..]))
            }
        } else if len >= 4 {
            (read_u32(bytes), read_u32(&bytes[len - 4..]))
        } else if len > 0 {
            let packed = (u64::from(bytes[0]) << 16)
                | (u64::from(bytes[len >> 1]) << 8)
                | u64::from(bytes[len - 1]);
            (packed, K0)
        } else {
            (K0, K1)
        };
        self.state = wymix(self.state ^ a ^ (len as u64), self.seed1 ^ b);
    }

    #[inline(always)]
    fn write_u8(&mut self, i: u8) {
        self.state = wymix(self.state ^ u64::from(i), self.seed1 ^ K0);
    }

    #[inline(always)]
    fn write_u16(&mut self, i: u16) {
        self.state = wymix(self.state ^ u64::from(i), self.seed1 ^ K0);
    }

    #[inline(always)]
    fn write_u32(&mut self, i: u32) {
        self.state = wymix(self.state ^ u64::from(i), self.seed1 ^ K0);
    }

    #[inline(always)]
    fn write_u64(&mut self, i: u64) {
        self.state = wymix(self.state ^ i, self.seed1 ^ K0);
    }

    #[inline(always)]
    fn write_usize(&mut self, i: usize) {
        self.state = wymix(self.state ^ (i as u64), self.seed1 ^ K0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_hasher_distinguishes_lengths_and_prefixes() {
        let bh = FastBuildHasher::new();
        let h_empty = bh.hash_one(&b""[..]);
        let h_zero1 = bh.hash_one(&b"\0"[..]);
        let h_zero2 = bh.hash_one(&b"\0\0"[..]);
        let h_a = bh.hash_one(&b"key:00000001"[..]);
        let h_b = bh.hash_one(&b"key:00000002"[..]);
        assert_ne!(h_empty, h_zero1);
        assert_ne!(h_zero1, h_zero2);
        assert_ne!(h_a, h_b);
    }

    #[test]
    fn hashes_all_lengths_0_to_4096_without_panic_and_distinguishes_tail_bytes() {
        let h = FastBuildHasher::new();
        for len in 0..=4096usize {
            let mut buf = vec![0x5au8; len];
            for (i, b) in buf.iter_mut().enumerate() {
                *b = ((i.wrapping_mul(31).wrapping_add(7)) & 0xff) as u8;
            }
            let h1 = h.hash_one(&buf[..]);
            if len > 0 {
                // Flip the very last byte and verify hash changes
                buf[len - 1] ^= 0x01;
                let h2 = h.hash_one(&buf[..]);
                assert_ne!(h1, h2, "tail byte flip did not change hash for len={len}");
            }
        }
    }

    #[test]
    fn large_shards_distribute_across_their_own_bucket_groups() {
        let hasher = FastBuildHasher { seed0: K0, seed1: K1 };
        let mut groups = [[false; 32]; 32];
        for key in 0..65_536u64 {
            let bucket_group = ((hasher.hash_one(key) >> 17) & 31) as usize;
            groups[hasher.shard_index(&key, 32)][bucket_group] = true;
        }
        assert!(groups.iter().all(|group| group.iter().all(|&seen| seen)));
    }

    #[test]
    fn shard_distribution_covers_all_shards() {
        let bh = FastBuildHasher::new();
        let mut counts = [0usize; 32];
        for i in 0..3200u64 {
            let key = format!("key:{i:08}");
            counts[bh.shard_index(key.as_bytes(), 32)] += 1;
        }
        assert!(counts.iter().all(|&c| c > 40), "uneven shards: {counts:?}");
    }
}

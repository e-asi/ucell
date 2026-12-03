//! Phase 0 standalone performance PoC suite (PoC-1 ~ PoC-5).
//! Compile: rustc --edition=2021 -O -C target-cpu=native poc_bench.rs -o poc_bench.exe

use std::alloc::{alloc, dealloc, Layout};
use std::cell::UnsafeCell;
use std::collections::{BinaryHeap, HashMap};
use std::hash::{BuildHasher, Hasher};
use std::hint::black_box;
use std::mem::size_of;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread;
use std::time::Instant;

// ---------------------------------------------------------------------------
// Fast FxHash for unboxed u64 & byte keys
// ---------------------------------------------------------------------------
#[derive(Clone, Copy, Default)]
struct FxHasher(u64);
impl Hasher for FxHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut h = self.0;
        for &b in bytes {
            h = (h.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x517cc1b727220a95);
        }
        self.0 = h;
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = fx_u64(self.0 ^ i);
    }
}
#[derive(Clone, Copy, Default)]
struct FxBuildHasher;
impl BuildHasher for FxBuildHasher {
    type Hasher = FxHasher;
    #[inline]
    fn build_hasher(&self) -> FxHasher {
        FxHasher(0)
    }
}

#[inline]
fn fx_u64(mut k: u64) -> u64 {
    k = (k ^ (k >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    k = (k ^ (k >> 27)).wrapping_mul(0x94d049bb133111eb);
    k ^ (k >> 31)
}

// ---------------------------------------------------------------------------
// Open-addressing FlatMap<u64, V> (empty=0, tombstone=u64::MAX, keys stored +1)
// ---------------------------------------------------------------------------
#[derive(Clone)]
struct FlatMap<V: Copy> {
    keys: Vec<u64>,
    vals: Vec<V>,
    len: usize,
    mask: usize,
}
impl<V: Copy + Default> FlatMap<V> {
    fn with_capacity(cap: usize) -> Self {
        let cap = cap.next_power_of_two().max(16);
        Self {
            keys: vec![0; cap],
            vals: vec![V::default(); cap],
            len: 0,
            mask: cap - 1,
        }
    }
    #[inline]
    fn grow_if_needed(&mut self, heap_bytes: &mut usize, limit: usize) {
        if (self.len + 1) * 10 >= self.keys.len() * 7 {
            let new_cap = self.keys.len() * 2;
            let added = new_cap * (size_of::<u64>() + size_of::<V>());
            assert!(*heap_bytes + added <= limit);
            *heap_bytes += added;
            let mut next = Self::with_capacity(new_cap);
            for (&k, &v) in self.keys.iter().zip(&self.vals) {
                if k != 0 && k != u64::MAX {
                    next.insert_no_grow(k - 1, v);
                }
            }
            *self = next;
        }
    }
    #[inline]
    fn insert_no_grow(&mut self, key: u64, val: V) {
        let ek = key + 1;
        let mut idx = (fx_u64(ek) as usize) & self.mask;
        let mut first_tomb = usize::MAX;
        loop {
            let cur = self.keys[idx];
            if cur == ek {
                self.vals[idx] = val;
                return;
            }
            if cur == 0 {
                let dst = if first_tomb != usize::MAX { first_tomb } else { idx };
                self.keys[dst] = ek;
                self.vals[dst] = val;
                self.len += 1;
                return;
            }
            if cur == u64::MAX && first_tomb == usize::MAX {
                first_tomb = idx;
            }
            idx = (idx + 1) & self.mask;
        }
    }
    #[inline]
    fn insert(&mut self, key: u64, val: V, heap_bytes: &mut usize, limit: usize) {
        self.grow_if_needed(heap_bytes, limit);
        self.insert_no_grow(key, val);
    }
    #[inline]
    fn get(&self, key: u64) -> Option<V> {
        let ek = key + 1;
        let mut idx = (fx_u64(ek) as usize) & self.mask;
        loop {
            let cur = self.keys[idx];
            if cur == ek {
                return Some(self.vals[idx]);
            }
            if cur == 0 {
                return None;
            }
            idx = (idx + 1) & self.mask;
        }
    }
    #[inline]
    fn remove(&mut self, key: u64) -> Option<V> {
        let ek = key + 1;
        let mut idx = (fx_u64(ek) as usize) & self.mask;
        loop {
            let cur = self.keys[idx];
            if cur == ek {
                let v = self.vals[idx];
                self.keys[idx] = u64::MAX;
                self.len -= 1;
                return Some(v);
            }
            if cur == 0 {
                return None;
            }
            idx = (idx + 1) & self.mask;
        }
    }
}

// ---------------------------------------------------------------------------
// PoC-1: 64-bit Unboxed Word + Loop Back-edge Reductions + Alloc-only Memory
// ---------------------------------------------------------------------------
struct SchedCtx {
    reductions: i32,
    yields: u64,
    heap_bytes: usize,
    max_bytes: usize,
}
impl SchedCtx {
    #[inline(always)]
    fn back_edge(&mut self) {
        self.reductions -= 1;
        if self.reductions <= 0 {
            self.on_yield();
        }
    }
    #[cold]
    #[inline(never)]
    fn on_yield(&mut self) {
        self.yields += 1;
        self.reductions = 4000;
    }
    #[inline]
    fn check_vec_grow(&mut self, vec: &mut Vec<u64>, extra: usize) {
        if vec.len() == vec.capacity() {
            let old = vec.capacity();
            vec.reserve(extra.max(1));
            let delta = (vec.capacity() - old) * size_of::<u64>();
            assert!(self.heap_bytes + delta <= self.max_bytes);
            self.heap_bytes += delta;
        }
    }
}

fn bench_poc1(size: u64, reps: usize) {
    let mut ctx = SchedCtx {
        reductions: 4000,
        yields: 0,
        heap_bytes: 0,
        max_bytes: 64 * 1024 * 1024,
    };
    let (mut v_ins, mut v_rd, mut v_upd, mut v_trv, mut v_del) = (0u128, 0u128, 0u128, 0u128, 0u128);
    let (mut m_ins, mut m_rd, mut m_upd, mut m_trv, mut m_del) = (0u128, 0u128, 0u128, 0u128, 0u128);

    // Warmup + measured
    for r in 0..(reps + 100) {
        // Vector
        let mut vec = Vec::with_capacity(size as usize);
        let t0 = Instant::now();
        let mut i = 0u64;
        while i < size {
            ctx.check_vec_grow(&mut vec, 1);
            vec.push(i + 1);
            i += 1;
            ctx.back_edge();
        }
        let d_ins = t0.elapsed().as_nanos();

        let t0 = Instant::now();
        let mut sum = 0u64;
        let n = vec.len();
        let mut j = 0usize;
        while j < n {
            sum = sum.wrapping_add(vec[j]);
            j += 1;
            ctx.back_edge();
        }
        let d_rd = t0.elapsed().as_nanos();
        assert_eq!(sum, size * (size + 1) / 2);

        let t0 = Instant::now();
        let mut j = 0usize;
        while j < n {
            vec[j] = (j as u64) + 2;
            j += 1;
            ctx.back_edge();
        }
        let d_upd = t0.elapsed().as_nanos();

        let t0 = Instant::now();
        let mut wsum = 0u64;
        for &v in &vec {
            wsum = wsum.wrapping_add(v);
            ctx.back_edge();
        }
        let d_trv = t0.elapsed().as_nanos();
        assert_eq!(wsum, size * (size + 1) / 2 + size);

        let t0 = Instant::now();
        while let Some(x) = vec.pop() {
            black_box(x);
            ctx.back_edge();
        }
        let d_del = t0.elapsed().as_nanos();

        if r >= 100 {
            v_ins += d_ins;
            v_rd += d_rd;
            v_upd += d_upd;
            v_trv += d_trv;
            v_del += d_del;
        }

        // Map<u64, u64>
        let mut map = FlatMap::<u64>::with_capacity(16);
        let t0 = Instant::now();
        let mut i = 1u64;
        while i <= size {
            map.insert(i, i, &mut ctx.heap_bytes, ctx.max_bytes);
            i += 1;
            ctx.back_edge();
        }
        let md_ins = t0.elapsed().as_nanos();

        let t0 = Instant::now();
        let mut msum = 0u64;
        let mut i = 1u64;
        while i <= size {
            msum = msum.wrapping_add(map.get(i).unwrap());
            i += 1;
            ctx.back_edge();
        }
        let md_rd = t0.elapsed().as_nanos();
        assert_eq!(msum, size * (size + 1) / 2);

        let t0 = Instant::now();
        let mut i = 1u64;
        while i <= size {
            map.insert(i, i + 1, &mut ctx.heap_bytes, ctx.max_bytes);
            i += 1;
            ctx.back_edge();
        }
        let md_upd = t0.elapsed().as_nanos();

        let t0 = Instant::now();
        let mut mwsum = 0u64;
        for (&k, &v) in map.keys.iter().zip(&map.vals) {
            if k != 0 && k != u64::MAX {
                mwsum = mwsum.wrapping_add(v);
            }
            ctx.back_edge();
        }
        let md_trv = t0.elapsed().as_nanos();
        assert_eq!(mwsum, size * (size + 1) / 2 + size);

        let t0 = Instant::now();
        let mut i = 1u64;
        while i <= size {
            black_box(map.remove(i).unwrap());
            i += 1;
            ctx.back_edge();
        }
        let md_del = t0.elapsed().as_nanos();

        if r >= 100 {
            m_ins += md_ins;
            m_rd += md_rd;
            m_upd += md_upd;
            m_trv += md_trv;
            m_del += md_del;
        }
        ctx.heap_bytes = 0;
    }

    let denom = (reps as f64) * (size as f64);
    let vi = v_ins as f64 / denom;
    let vr = v_rd as f64 / denom;
    let vu = v_upd as f64 / denom;
    let vt = v_trv as f64 / denom;
    let vd = v_del as f64 / denom;
    let vtot = vi + vr + vu + vt + vd;

    let mi = m_ins as f64 / denom;
    let mr = m_rd as f64 / denom;
    let mu = m_upd as f64 / denom;
    let mt = m_trv as f64 / denom;
    let md = m_del as f64 / denom;
    let mtot = mi + mr + mu + mt + md;

    println!(
        "[PoC-1] size={size} Vec<u64>: total={vtot:.2} ns/item (ins={vi:.2}, rd={vr:.2}, upd={vu:.2}, trv={vt:.2}, del={vd:.2}) yields={}",
        ctx.yields
    );
    println!(
        "[PoC-1] size={size} Map<u64,u64>: total={mtot:.2} ns/item (ins={mi:.2}, rd={mr:.2}, upd={mu:.2}, trv={mt:.2}, del={md:.2})"
    );
}

// ---------------------------------------------------------------------------
// PoC-2: Arc-CoW Containers for Set & Queue (keeping read-loop clone())
// ---------------------------------------------------------------------------
#[derive(Clone)]
struct CowSet {
    entries: Arc<FlatMap<bool>>,
}
impl CowSet {
    fn new() -> Self {
        Self {
            entries: Arc::new(FlatMap::with_capacity(16)),
        }
    }
    #[inline]
    fn add(mut self, elem: u64, heap_bytes: &mut usize, limit: usize) -> Self {
        Arc::make_mut(&mut self.entries).insert(elem, true, heap_bytes, limit);
        self
    }
    #[inline]
    fn is_element(&self, elem: u64) -> bool {
        self.entries.get(elem).is_some()
    }
    #[inline]
    fn del(mut self, elem: u64) -> Self {
        Arc::make_mut(&mut self.entries).remove(elem);
        self
    }
}

#[derive(Clone)]
struct CowQueue {
    incoming: Arc<Vec<u64>>,
    outgoing: Arc<Vec<u64>>,
}
impl CowQueue {
    fn new() -> Self {
        Self {
            incoming: Arc::new(Vec::new()),
            outgoing: Arc::new(Vec::new()),
        }
    }
    #[inline]
    fn push(mut self, val: u64) -> Self {
        Arc::make_mut(&mut self.incoming).push(val);
        self
    }
    #[inline]
    fn peek(&self) -> Option<u64> {
        if let Some(&v) = self.outgoing.last() {
            return Some(v);
        }
        self.incoming.first().copied()
    }
    #[inline]
    fn pop(mut self) -> (Self, Option<u64>) {
        if self.outgoing.is_empty() && !self.incoming.is_empty() {
            let out = Arc::make_mut(&mut self.outgoing);
            let inc = Arc::make_mut(&mut self.incoming);
            out.extend(inc.iter().rev().copied());
            inc.clear();
        }
        let v = Arc::make_mut(&mut self.outgoing).pop();
        (self, v)
    }
}

fn bench_poc2(size: u64, reps: usize) {
    let mut ctx = SchedCtx {
        reductions: 4000,
        yields: 0,
        heap_bytes: 0,
        max_bytes: 64 * 1024 * 1024,
    };
    let (mut s_ins, mut s_rd, mut s_trv, mut s_del) = (0u128, 0u128, 0u128, 0u128);
    let (mut q_ins, mut q_rd, mut q_trv, mut q_del) = (0u128, 0u128, 0u128, 0u128);

    for r in 0..(reps + 100) {
        // Set with explicit clone() in read loop
        let mut set = CowSet::new();
        let t0 = Instant::now();
        let mut i = 1u64;
        while i <= size {
            set = set.add(i, &mut ctx.heap_bytes, ctx.max_bytes);
            i += 1;
            ctx.back_edge();
        }
        let d_ins = t0.elapsed().as_nanos();

        let t0 = Instant::now();
        let mut hits = 0u64;
        let mut i = 1u64;
        while i <= size {
            let cloned = set.clone();
            if cloned.is_element(i) {
                hits += 1;
            }
            i += 1;
            ctx.back_edge();
        }
        let d_rd = t0.elapsed().as_nanos();
        assert_eq!(hits, size);

        let trv_snap = set.clone();
        let t0 = Instant::now();
        let mut sum = 0u64;
        for (&k, _) in trv_snap.entries.keys.iter().zip(&trv_snap.entries.vals) {
            if k != 0 && k != u64::MAX {
                sum = sum.wrapping_add(k - 1);
            }
            ctx.back_edge();
        }
        let d_trv = t0.elapsed().as_nanos();
        drop(trv_snap);
        assert_eq!(sum, size * (size + 1) / 2);

        let t0 = Instant::now();
        let mut i = 1u64;
        while i <= size {
            set = set.del(i);
            i += 1;
            ctx.back_edge();
        }
        let d_del = t0.elapsed().as_nanos();
        assert_eq!(set.entries.len, 0);

        if r >= 100 {
            s_ins += d_ins;
            s_rd += d_rd;
            s_trv += d_trv;
            s_del += d_del;
        }

        // Queue with explicit clone() in read loop
        let mut q = CowQueue::new();
        let t0 = Instant::now();
        let mut i = 1u64;
        while i <= size {
            q = q.push(i);
            i += 1;
            ctx.back_edge();
        }
        let qd_ins = t0.elapsed().as_nanos();

        let t0 = Instant::now();
        let mut qsum = 0u64;
        let mut i = 0u64;
        while i < size {
            let cloned = q.clone();
            qsum = qsum.wrapping_add(cloned.peek().unwrap());
            i += 1;
            ctx.back_edge();
        }
        let qd_rd = t0.elapsed().as_nanos();
        assert_eq!(qsum, size);

        let q_snap = q.clone();
        let t0 = Instant::now();
        let mut qtrv = 0u64;
        for &v in q_snap.outgoing.iter().rev().chain(q_snap.incoming.iter()) {
            qtrv = qtrv.wrapping_add(v);
            ctx.back_edge();
        }
        let qd_trv = t0.elapsed().as_nanos();
        drop(q_snap);
        assert_eq!(qtrv, size * (size + 1) / 2);

        let t0 = Instant::now();
        let mut qdsum = 0u64;
        let mut i = 0u64;
        while i < size {
            let (next, item) = q.pop();
            q = next;
            qdsum = qdsum.wrapping_add(item.unwrap());
            i += 1;
            ctx.back_edge();
        }
        let qd_del = t0.elapsed().as_nanos();
        assert_eq!(qdsum, size * (size + 1) / 2);

        if r >= 100 {
            q_ins += qd_ins;
            q_rd += qd_rd;
            q_trv += qd_trv;
            q_del += qd_del;
        }
        ctx.heap_bytes = 0;
    }

    let denom = (reps as f64) * (size as f64);
    let si = s_ins as f64 / denom;
    let sr = s_rd as f64 / denom;
    let st = s_trv as f64 / denom;
    let sd = s_del as f64 / denom;
    let stot = si + sr + st + sd;

    let qi = q_ins as f64 / denom;
    let qr = q_rd as f64 / denom;
    let qt = q_trv as f64 / denom;
    let qd = q_del as f64 / denom;
    let qtot = qi + qr + qt + qd;

    println!(
        "[PoC-2] size={size} CowSet: total={stot:.2} ns/item (ins={si:.2}, rd_with_clone={sr:.2}, trv={st:.2}, del={sd:.2})"
    );
    println!(
        "[PoC-2] size={size} CowQueue: total={qtot:.2} ns/item (ins={qi:.2}, rd_with_clone={qr:.2}, trv={qt:.2}, del={qd:.2})"
    );
}

// ---------------------------------------------------------------------------
// PoC-3: Shared Table (Old Global RwLock + Box/Arc + Global Atomic vs Lock-Free SlotDir + SmallBytes + Per-Shard)
// ---------------------------------------------------------------------------
#[repr(align(64))]
struct AlignedShard<T>(RwLock<T>);

// Old model
struct OldRow {
    _version: u64,
    bytes: Arc<[u8]>,
}
struct OldTable {
    shards: Vec<AlignedShard<HashMap<Box<[u8]>, OldRow, FxBuildHasher>>>,
    size: AtomicUsize,
    bytes: AtomicUsize,
}
impl OldTable {
    fn new(shards: usize) -> Self {
        Self {
            shards: (0..shards)
                .map(|_| AlignedShard(RwLock::new(HashMap::with_hasher(FxBuildHasher))))
                .collect(),
            size: AtomicUsize::new(0),
            bytes: AtomicUsize::new(0),
        }
    }
    #[inline]
    fn shard_idx(&self, k: &[u8]) -> usize {
        let mut h = FxHasher(0);
        h.write(k);
        (h.finish() as usize) & (self.shards.len() - 1)
    }
    fn put(&self, k: &[u8], v: &[u8]) {
        let idx = self.shard_idx(k);
        let mut map = self.shards[idx].0.write().unwrap();
        let key: Box<[u8]> = k.into();
        let val = OldRow {
            _version: 1,
            bytes: Arc::from(v),
        };
        if let Some(old) = map.get_mut(key.as_ref()) {
            let old_len = old.bytes.len();
            *old = val;
            self.bytes.fetch_add(v.len().wrapping_sub(old_len), Ordering::Relaxed);
        } else {
            let kl = key.len();
            map.insert(key, val);
            self.size.fetch_add(1, Ordering::Relaxed);
            self.bytes.fetch_add(kl + v.len(), Ordering::Relaxed);
        }
    }
    fn get(&self, k: &[u8]) -> Option<Arc<[u8]>> {
        let idx = self.shard_idx(k);
        let map = self.shards[idx].0.read().unwrap();
        map.get(k).map(|r| Arc::clone(&r.bytes))
    }
}
struct OldRegistry {
    tables: RwLock<HashMap<u64, Arc<OldTable>>>,
}

// New model: SmallBytes (<= 24B inline) + Lock-Free Slot Directory + Per-Shard Accounting
#[derive(Clone, Eq)]
enum SmallBytes {
    Inline { len: u8, buf: [u8; 23] },
    Heap(Arc<[u8]>),
}
impl SmallBytes {
    #[inline]
    fn from_slice(s: &[u8]) -> Self {
        if s.len() <= 23 {
            let mut buf = [0u8; 23];
            buf[..s.len()].copy_from_slice(s);
            Self::Inline {
                len: s.len() as u8,
                buf,
            }
        } else {
            Self::Heap(Arc::from(s))
        }
    }
    #[inline]
    fn as_slice(&self) -> &[u8] {
        match self {
            Self::Inline { len, buf } => &buf[..usize::from(*len)],
            Self::Heap(b) => b,
        }
    }
}
impl PartialEq for SmallBytes {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}
impl std::hash::Hash for SmallBytes {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        let s = self.as_slice();
        if s.len() == 8 {
            state.write_u64(u64::from_ne_bytes(s.try_into().unwrap()));
        } else {
            state.write(s);
        }
    }
}
#[derive(Clone)]
struct NewRow {
    _version: u64,
    bytes: SmallBytes,
}
struct NewShard {
    entries: HashMap<SmallBytes, NewRow, FxBuildHasher>,
    local_rows: usize,
    local_bytes: usize,
}
struct NewTable {
    generation: AtomicU64,
    shards: Vec<AlignedShard<NewShard>>,
}
impl NewTable {
    fn new(shards: usize, gen: u64) -> Self {
        Self {
            generation: AtomicU64::new(gen),
            shards: (0..shards)
                .map(|_| {
                    AlignedShard(RwLock::new(NewShard {
                        entries: HashMap::with_hasher(FxBuildHasher),
                        local_rows: 0,
                        local_bytes: 0,
                    }))
                })
                .collect(),
        }
    }
    #[inline]
    fn shard_idx(&self, k: &[u8]) -> usize {
        let h = if k.len() == 8 {
            fx_u64(u64::from_ne_bytes(k.try_into().unwrap()))
        } else {
            let mut f = FxHasher(0);
            f.write(k);
            f.finish()
        };
        (h as usize) & (self.shards.len() - 1)
    }
    #[inline]
    fn put(&self, k: &[u8], v: &[u8]) {
        let idx = self.shard_idx(k);
        let key = SmallBytes::from_slice(k);
        let val = NewRow {
            _version: 1,
            bytes: SmallBytes::from_slice(v),
        };
        let mut shard = self.shards[idx].0.write().unwrap();
        let old_len = if let Some(old) = shard.entries.get_mut(&key) {
            let old_len = old.bytes.as_slice().len();
            *old = val;
            Some(old_len)
        } else {
            shard.entries.insert(key, val);
            None
        };
        if let Some(old_len) = old_len {
            shard.local_bytes = shard.local_bytes + v.len() - old_len;
        } else {
            shard.local_rows += 1;
            shard.local_bytes += k.len() + v.len();
        }
    }
    #[inline]
    fn get(&self, k: &[u8]) -> Option<SmallBytes> {
        let idx = self.shard_idx(k);
        let key = SmallBytes::from_slice(k);
        let shard = self.shards[idx].0.read().unwrap();
        shard.entries.get(&key).map(|r| r.bytes.clone())
    }
}
struct SlotDirectory {
    slots: Vec<AtomicPtr<NewTable>>,
}
impl SlotDirectory {
    fn new(cap: usize) -> Self {
        Self {
            slots: (0..cap).map(|_| AtomicPtr::new(ptr::null_mut())).collect(),
        }
    }
    fn install(&self, idx: usize, table: Box<NewTable>) -> u64 {
        let gen = table.generation.load(Ordering::Relaxed);
        let raw = Box::into_raw(table);
        self.slots[idx].store(raw, Ordering::Release);
        (gen << 16) | (idx as u64)
    }
    #[inline]
    fn lookup(&self, handle: u64) -> Option<&NewTable> {
        let idx = (handle & 0xffff) as usize;
        let gen = handle >> 16;
        let ptr = self.slots.get(idx)?.load(Ordering::Acquire);
        if ptr.is_null() {
            return None;
        }
        let tbl = unsafe { &*ptr };
        (tbl.generation.load(Ordering::Acquire) == gen).then_some(tbl)
    }
}
impl Drop for SlotDirectory {
    fn drop(&mut self) {
        for s in &self.slots {
            let ptr = s.load(Ordering::Acquire);
            if !ptr.is_null() {
                unsafe { drop(Box::from_raw(ptr)) };
            }
        }
    }
}

fn bench_poc3() {
    let keys_n = 4096u64;
    let ops_per_thread = 100_000usize;
    let old_reg = Arc::new(OldRegistry {
        tables: RwLock::new(HashMap::from([(1u64, Arc::new(OldTable::new(32)))])),
    });
    let new_dir = Arc::new(SlotDirectory::new(64));
    let new_handle = new_dir.install(0, Box::new(NewTable::new(32, 1)));

    for k in 0..keys_n {
        let kb = k.to_be_bytes();
        old_reg.tables.read().unwrap().get(&1).unwrap().put(&kb, &kb);
        new_dir.lookup(new_handle).unwrap().put(&kb, &kb);
    }

    for &(label, write_mod) in &[("90R/10W", 10usize), ("50R/50W", 2usize)] {
        for &threads in &[1usize, 2, 4, 8] {
            let t0 = Instant::now();
            thread::scope(|s| {
                for tid in 0..threads {
                    let reg = Arc::clone(&old_reg);
                    s.spawn(move || {
                        let mut x = (tid as u64).wrapping_add(1).wrapping_mul(0x9e3779b97f4a7c15);
                        for i in 0..ops_per_thread {
                            x ^= x << 13;
                            x ^= x >> 7;
                            x ^= x << 17;
                            let k = (x & (keys_n - 1)).to_be_bytes();
                            let guard = reg.tables.read().unwrap();
                            let tbl = guard.get(&1).unwrap();
                            if i % write_mod == 0 {
                                tbl.put(&k, &k);
                            } else {
                                black_box(tbl.get(&k));
                            }
                        }
                    });
                }
            });
            let old_ns = t0.elapsed().as_nanos() as f64;
            let total_ops = (threads * ops_per_thread) as f64;
            let old_mops = total_ops * 1000.0 / old_ns;
            let old_op_ns = old_ns / (ops_per_thread as f64);

            let t0 = Instant::now();
            thread::scope(|s| {
                for tid in 0..threads {
                    let dir = Arc::clone(&new_dir);
                    s.spawn(move || {
                        let mut x = (tid as u64).wrapping_add(1).wrapping_mul(0x9e3779b97f4a7c15);
                        for i in 0..ops_per_thread {
                            x ^= x << 13;
                            x ^= x >> 7;
                            x ^= x << 17;
                            let k = (x & (keys_n - 1)).to_be_bytes();
                            let tbl = dir.lookup(new_handle).unwrap();
                            if i % write_mod == 0 {
                                tbl.put(&k, &k);
                            } else {
                                black_box(tbl.get(&k));
                            }
                        }
                    });
                }
            });
            let new_ns = t0.elapsed().as_nanos() as f64;
            let new_mops = total_ops * 1000.0 / new_ns;
            let new_op_ns = new_ns / (ops_per_thread as f64);
            println!(
                "[PoC-3] {label} {threads}T: Old={old_mops:.2} Mops/s ({old_op_ns:.1} ns/op) | New={new_mops:.2} Mops/s ({new_op_ns:.1} ns/op) | Speedup={:.2}x",
                new_mops / old_mops
            );
        }
    }
}

// ---------------------------------------------------------------------------
// PoC-4: Global Mutex BinaryHeap vs Per-Worker 4-Level 64-Slot Hierarchical Wheel
// ---------------------------------------------------------------------------
#[derive(Eq, PartialEq)]
struct OldHeapItem {
    due: u64,
    id: u64,
}
impl Ord for OldHeapItem {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        other.due.cmp(&self.due).then_with(|| other.id.cmp(&self.id))
    }
}
impl PartialOrd for OldHeapItem {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
struct OldWaitRegistry {
    next_id: u64,
    heap: BinaryHeap<OldHeapItem>,
    active: HashMap<u64, u64, FxBuildHasher>,
}
impl OldWaitRegistry {
    fn new() -> Self {
        Self {
            next_id: 1,
            heap: BinaryHeap::new(),
            active: HashMap::with_hasher(FxBuildHasher),
        }
    }
    fn insert(&mut self, due: u64, payload: u64) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.active.insert(id, payload);
        self.heap.push(OldHeapItem { due, id });
        id
    }
    fn cancel(&mut self, id: u64) -> bool {
        self.active.remove(&id).is_some()
    }
    fn expire(&mut self, now: u64) -> usize {
        let mut fired = 0usize;
        while let Some(top) = self.heap.peek() {
            if top.due > now {
                break;
            }
            let top = self.heap.pop().unwrap();
            if self.active.remove(&top.id).is_some() {
                fired += 1;
            }
        }
        fired
    }
}

const NONE_U32: u32 = u32::MAX;
#[derive(Clone, Copy)]
#[allow(dead_code)]
struct TimerNode {
    due_tick: u64,
    actor_id: u64,
    ticket: u64,
    prev: u32,
    next: u32,
    slot_ref: u16, // level(2 bits) | slot(6 bits) | active(1 bit at bit 8)
    gen: u16,
}
struct WheelLevel {
    bitmap: u64,
    heads: [u32; 64],
}
impl WheelLevel {
    fn new() -> Self {
        Self {
            bitmap: 0,
            heads: [NONE_U32; 64],
        }
    }
}
struct HierarchicalWheel {
    current_tick: u64,
    levels: [WheelLevel; 4],
    nodes: Vec<TimerNode>,
    free_head: u32,
    active: usize,
}
impl HierarchicalWheel {
    fn with_capacity(cap: usize) -> Self {
        Self {
            current_tick: 0,
            levels: [WheelLevel::new(), WheelLevel::new(), WheelLevel::new(), WheelLevel::new()],
            nodes: Vec::with_capacity(cap),
            free_head: NONE_U32,
            active: 0,
        }
    }
    #[inline]
    fn locate(&self, due_tick: u64) -> (usize, usize) {
        let delta = due_tick.saturating_sub(self.current_tick);
        if delta < 64 {
            (0, (due_tick as usize) & 63)
        } else if delta < 4096 {
            (1, ((due_tick >> 6) as usize) & 63)
        } else if delta < 262_144 {
            (2, ((due_tick >> 12) as usize) & 63)
        } else {
            (3, ((due_tick >> 18) as usize) & 63)
        }
    }
    #[inline]
    fn link_into(&mut self, id: u32, lvl: usize, slot: usize) {
        let old_head = self.levels[lvl].heads[slot];
        self.nodes[id as usize].prev = NONE_U32;
        self.nodes[id as usize].next = old_head;
        self.nodes[id as usize].slot_ref = ((lvl as u16) << 6) | (slot as u16) | 0x100;
        if old_head != NONE_U32 {
            self.nodes[old_head as usize].prev = id;
        }
        self.levels[lvl].heads[slot] = id;
        self.levels[lvl].bitmap |= 1u64 << slot;
    }
    #[inline]
    fn insert(&mut self, delay_ticks: u64, actor_id: u64, ticket: u64) -> u64 {
        let due = self.current_tick + delay_ticks;
        let (lvl, slot) = self.locate(due);
        let id = if self.free_head != NONE_U32 {
            let id = self.free_head;
            self.free_head = self.nodes[id as usize].next;
            let gen = self.nodes[id as usize].gen.wrapping_add(1);
            self.nodes[id as usize] = TimerNode {
                due_tick: due,
                actor_id,
                ticket,
                prev: NONE_U32,
                next: NONE_U32,
                slot_ref: 0,
                gen,
            };
            id
        } else {
            let id = self.nodes.len() as u32;
            self.nodes.push(TimerNode {
                due_tick: due,
                actor_id,
                ticket,
                prev: NONE_U32,
                next: NONE_U32,
                slot_ref: 0,
                gen: 1,
            });
            id
        };
        self.link_into(id, lvl, slot);
        self.active += 1;
        ((self.nodes[id as usize].gen as u64) << 32) | (id as u64)
    }
    #[inline]
    fn unlink_and_free(&mut self, id: u32) {
        let node = self.nodes[id as usize];
        let lvl = ((node.slot_ref >> 6) & 3) as usize;
        let slot = (node.slot_ref & 63) as usize;
        if node.prev != NONE_U32 {
            self.nodes[node.prev as usize].next = node.next;
        } else {
            self.levels[lvl].heads[slot] = node.next;
            if node.next == NONE_U32 {
                self.levels[lvl].bitmap &= !(1u64 << slot);
            }
        }
        if node.next != NONE_U32 {
            self.nodes[node.next as usize].prev = node.prev;
        }
        self.nodes[id as usize].slot_ref = 0;
        self.nodes[id as usize].next = self.free_head;
        self.free_head = id;
        self.active -= 1;
    }
    #[inline]
    fn cancel(&mut self, handle: u64) -> bool {
        let id = (handle & 0xffff_ffff) as u32;
        let gen = (handle >> 32) as u16;
        let Some(node) = self.nodes.get(id as usize) else {
            return false;
        };
        if node.gen != gen || (node.slot_ref & 0x100) == 0 {
            return false;
        }
        self.unlink_and_free(id);
        true
    }
    fn advance_to(&mut self, target_tick: u64) -> usize {
        let mut fired = 0usize;
        while self.current_tick < target_tick {
            self.current_tick += 1;
            let tick = self.current_tick;
            // Cascade higher levels on boundaries
            for lvl in 1..4usize {
                let shift = lvl * 6;
                if (tick & ((1u64 << shift) - 1)) != 0 {
                    break;
                }
                let slot = ((tick >> shift) as usize) & 63;
                let mut cur = self.levels[lvl].heads[slot];
                self.levels[lvl].heads[slot] = NONE_U32;
                self.levels[lvl].bitmap &= !(1u64 << slot);
                while cur != NONE_U32 {
                    let next = self.nodes[cur as usize].next;
                    let due = self.nodes[cur as usize].due_tick;
                    if due <= self.current_tick {
                        self.nodes[cur as usize].slot_ref = 0;
                        self.nodes[cur as usize].next = self.free_head;
                        self.free_head = cur;
                        self.active -= 1;
                        fired += 1;
                    } else {
                        let (nl, ns) = self.locate(due);
                        self.link_into(cur, nl, ns);
                    }
                    cur = next;
                }
            }
            let s0 = (tick as usize) & 63;
            let mut cur = self.levels[0].heads[s0];
            if cur != NONE_U32 {
                self.levels[0].heads[s0] = NONE_U32;
                self.levels[0].bitmap &= !(1u64 << s0);
                while cur != NONE_U32 {
                    let next = self.nodes[cur as usize].next;
                    self.nodes[cur as usize].slot_ref = 0;
                    self.nodes[cur as usize].next = self.free_head;
                    self.free_head = cur;
                    self.active -= 1;
                    fired += 1;
                    cur = next;
                }
            }
        }
        fired
    }
}

fn bench_poc4() {
    println!(
        "[PoC-4] TimerNode size={}B, 1M nodes raw slab={:.2} MB",
        size_of::<TimerNode>(),
        (1_000_000 * size_of::<TimerNode>()) as f64 / (1024.0 * 1024.0)
    );
    for &total_timers in &[100_000usize, 1_000_000usize] {
        for &threads in &[1usize, 4, 8] {
            let per_thread = total_timers / threads;
            // Old global Mutex
            let old = Arc::new(Mutex::new(OldWaitRegistry::new()));
            let t0 = Instant::now();
            thread::scope(|s| {
                for tid in 0..threads {
                    let reg = Arc::clone(&old);
                    s.spawn(move || {
                        let mut handles = Vec::with_capacity(per_thread);
                        for i in 0..per_thread {
                            let due = ((i % 4096) + 1) as u64;
                            handles.push(reg.lock().unwrap().insert(due, (tid * per_thread + i) as u64));
                        }
                        for i in (0..per_thread).step_by(2) {
                            black_box(reg.lock().unwrap().cancel(handles[i]));
                        }
                    });
                }
            });
            let old_ic_ns = t0.elapsed().as_nanos() as f64;
            let t_exp = Instant::now();
            let old_fired = old.lock().unwrap().expire(5000);
            let old_exp_ns = t_exp.elapsed().as_nanos() as f64;
            let old_op_ns = (old_ic_ns + old_exp_ns) / (total_timers as f64 * 1.5);

            // New per-worker hierarchical wheel
            let t0 = Instant::now();
            let mut total_fired = 0usize;
            let wheels: Vec<usize> = thread::scope(|s| {
                let mut joins = Vec::with_capacity(threads);
                for tid in 0..threads {
                    joins.push(s.spawn(move || {
                        let mut wheel = HierarchicalWheel::with_capacity(per_thread);
                        let mut handles = Vec::with_capacity(per_thread);
                        for i in 0..per_thread {
                            let delay = ((i % 4096) + 1) as u64;
                            handles.push(wheel.insert(delay, tid as u64, i as u64));
                        }
                        for i in (0..per_thread).step_by(2) {
                            black_box(wheel.cancel(handles[i]));
                        }
                        wheel.advance_to(5000)
                    }));
                }
                joins.into_iter().map(|j| j.join().unwrap()).collect()
            });
            for f in wheels {
                total_fired += f;
            }
            let new_ns = t0.elapsed().as_nanos() as f64;
            let new_op_ns = new_ns / (total_timers as f64 * 1.5);
            assert_eq!(old_fired, total_fired);
            println!(
                "[PoC-4] N={total_timers} {threads}T: Old={old_op_ns:.1} ns/op | New={new_op_ns:.1} ns/op | Speedup={:.2}x (fired={total_fired})",
                old_op_ns / new_op_ns
            );
        }
    }
}

// ---------------------------------------------------------------------------
// PoC-5: Hot/Cold Split Actor + Lock-Free MPSC + UnsafeCell State vs Mutex<VecDeque>
// ---------------------------------------------------------------------------
#[repr(C)]
struct WordNode {
    next: AtomicPtr<WordNode>,
    payload: [u64; 2],
}
#[repr(align(64))]
struct CachePadded<T>(T);

struct LockFreeInbox {
    head: CachePadded<AtomicPtr<WordNode>>,
    tail: CachePadded<UnsafeCell<*mut WordNode>>,
}
unsafe impl Sync for LockFreeInbox {}
unsafe impl Send for LockFreeInbox {}
impl LockFreeInbox {
    fn new() -> Self {
        let stub = Box::into_raw(Box::new(WordNode {
            next: AtomicPtr::new(ptr::null_mut()),
            payload: [0; 2],
        }));
        Self {
            head: CachePadded(AtomicPtr::new(stub)),
            tail: CachePadded(UnsafeCell::new(stub)),
        }
    }
    #[inline]
    fn push(&self, node: *mut WordNode) {
        unsafe { (*node).next.store(ptr::null_mut(), Ordering::Relaxed) };
        let prev = self.head.0.swap(node, Ordering::AcqRel);
        unsafe { (*prev).next.store(node, Ordering::Release) };
    }
    #[inline]
    unsafe fn pop(&self) -> Option<(*mut WordNode, [u64; 2])> {
        let tail = *self.tail.0.get();
        let next = (*tail).next.load(Ordering::Acquire);
        if next.is_null() {
            return None;
        }
        *self.tail.0.get() = next;
        let payload = (*next).payload;
        Some((tail, payload))
    }
}
impl Drop for LockFreeInbox {
    fn drop(&mut self) {
        unsafe {
            let mut cur = *self.tail.0.get();
            while !cur.is_null() {
                let next = (*cur).next.load(Ordering::Relaxed);
                drop(Box::from_raw(cur));
                cur = next;
            }
        }
    }
}

#[repr(align(64))]
#[allow(dead_code)]
struct HotActor {
    scheduled: AtomicBool,
    reductions: UnsafeCell<i32>,
    state: UnsafeCell<[u64; 4]>,
    cold: Option<Box<ColdActor>>,
    inbox: LockFreeInbox,
}
unsafe impl Sync for HotActor {}
struct ColdActor {
    _diag_name: String,
    _upgrades: Vec<u64>,
}
impl HotActor {
    fn new() -> Self {
        Self {
            scheduled: AtomicBool::new(false),
            reductions: UnsafeCell::new(4000),
            state: UnsafeCell::new([0; 4]),
            inbox: LockFreeInbox::new(),
            cold: None,
        }
    }
}

// Old model
struct OldActor {
    inbox: Mutex<std::collections::VecDeque<Box<[u64; 2]>>>,
    state: Mutex<Vec<Option<u64>>>,
}
impl OldActor {
    fn new() -> Self {
        Self {
            inbox: Mutex::new(std::collections::VecDeque::new()),
            state: Mutex::new(vec![Some(0); 4]),
        }
    }
}

struct NodeSlab {
    pool: Vec<*mut WordNode>,
}
impl NodeSlab {
    fn with_capacity(n: usize) -> Self {
        let mut pool = Vec::with_capacity(n);
        let layout = Layout::new::<WordNode>();
        for _ in 0..n {
            let p = unsafe { alloc(layout) as *mut WordNode };
            pool.push(p);
        }
        Self { pool }
    }
    #[inline]
    fn take(&mut self, payload: [u64; 2]) -> *mut WordNode {
        let p = self.pool.pop().unwrap_or_else(|| unsafe {
            alloc(Layout::new::<WordNode>()) as *mut WordNode
        });
        unsafe {
            ptr::write(
                p,
                WordNode {
                    next: AtomicPtr::new(ptr::null_mut()),
                    payload,
                },
            );
        }
        p
    }
    #[inline]
    fn give(&mut self, p: *mut WordNode) {
        self.pool.push(p);
    }
}
impl Drop for NodeSlab {
    fn drop(&mut self) {
        let layout = Layout::new::<WordNode>();
        for p in self.pool.drain(..) {
            unsafe { dealloc(p.cast(), layout) };
        }
    }
}

fn bench_poc5() {
    println!(
        "[PoC-5] size_of::<HotActor>() = {} B (threshold <= 256 B)",
        size_of::<HotActor>()
    );
    assert!(size_of::<HotActor>() <= 256);

    // 1v1 Ping-Pong (100,000 roundtrips = 200,000 messages)
    let roundtrips = 100_000usize;
    let old_a = Arc::new(OldActor::new());
    let old_b = Arc::new(OldActor::new());
    let t0 = Instant::now();
    thread::scope(|s| {
        let a1 = Arc::clone(&old_a);
        let b1 = Arc::clone(&old_b);
        s.spawn(move || {
            for i in 0..roundtrips {
                b1.inbox.lock().unwrap().push_back(Box::new([i as u64, 1]));
                loop {
                    if let Some(msg) = a1.inbox.lock().unwrap().pop_front() {
                        let mut st = a1.state.lock().unwrap();
                        st[0] = Some(st[0].unwrap() + msg[0]);
                        break;
                    }
                    std::hint::spin_loop();
                }
            }
        });
        let a2 = Arc::clone(&old_a);
        let b2 = Arc::clone(&old_b);
        s.spawn(move || {
            for _ in 0..roundtrips {
                loop {
                    if let Some(msg) = b2.inbox.lock().unwrap().pop_front() {
                        let mut st = b2.state.lock().unwrap();
                        let reply_val = st[0].unwrap() + msg[0];
                        st[0] = Some(reply_val);
                        a2.inbox.lock().unwrap().push_back(Box::new([reply_val, 1]));
                        break;
                    }
                    std::hint::spin_loop();
                }
            }
        });
    });
    let old_pp_ns = t0.elapsed().as_nanos() as f64 / (2.0 * roundtrips as f64);

    let hot_a = Arc::new(HotActor::new());
    let hot_b = Arc::new(HotActor::new());
    let t0 = Instant::now();
    thread::scope(|s| {
        let a1 = Arc::clone(&hot_a);
        let b1 = Arc::clone(&hot_b);
        s.spawn(move || {
            let mut slab = NodeSlab::with_capacity(64);
            for i in 0..roundtrips {
                let n = slab.take([i as u64, 1]);
                b1.inbox.push(n);
                loop {
                    if let Some((retired, msg)) = unsafe { a1.inbox.pop() } {
                        unsafe {
                            (*a1.state.get())[0] = (*a1.state.get())[0].wrapping_add(msg[0]);
                        }
                        slab.give(retired);
                        break;
                    }
                    std::hint::spin_loop();
                }
            }
        });
        let a2 = Arc::clone(&hot_a);
        let b2 = Arc::clone(&hot_b);
        s.spawn(move || {
            let mut slab = NodeSlab::with_capacity(64);
            for _ in 0..roundtrips {
                loop {
                    if let Some((retired, msg)) = unsafe { b2.inbox.pop() } {
                        unsafe {
                            (*b2.state.get())[0] = (*b2.state.get())[0].wrapping_add(msg[0]);
                        }
                        slab.give(retired);
                        let reply = slab.take(msg);
                        a2.inbox.push(reply);
                        break;
                    }
                    std::hint::spin_loop();
                }
            }
        });
    });
    let new_pp_ns = t0.elapsed().as_nanos() as f64 / (2.0 * roundtrips as f64);
    println!(
        "[PoC-5] 1v1 PingPong (200k msgs): Old={old_pp_ns:.1} ns/msg | New={new_pp_ns:.1} ns/msg | Speedup={:.2}x",
        old_pp_ns / new_pp_ns
    );

    // 4->1 Fan-In (400,000 messages)
    let per_prod = 100_000usize;
    let total_fanin = 4 * per_prod;
    let old_sink = Arc::new(OldActor::new());
    let t0 = Instant::now();
    thread::scope(|s| {
        for _ in 0..4 {
            let sink = Arc::clone(&old_sink);
            s.spawn(move || {
                for i in 0..per_prod {
                    sink.inbox.lock().unwrap().push_back(Box::new([i as u64, 1]));
                }
            });
        }
        let sink = Arc::clone(&old_sink);
        s.spawn(move || {
            let mut got = 0usize;
            while got < total_fanin {
                if let Some(msg) = sink.inbox.lock().unwrap().pop_front() {
                    let mut st = sink.state.lock().unwrap();
                    st[0] = Some(st[0].unwrap().wrapping_add(msg[0]));
                    got += 1;
                }
            }
        });
    });
    let old_fi_ns = t0.elapsed().as_nanos() as f64 / total_fanin as f64;
    let old_fi_mops = total_fanin as f64 * 1000.0 / t0.elapsed().as_nanos() as f64;

    let hot_sink = Arc::new(HotActor::new());
    let t0 = Instant::now();
    thread::scope(|s| {
        for _ in 0..4 {
            let sink = Arc::clone(&hot_sink);
            s.spawn(move || {
                let mut slab = NodeSlab::with_capacity(per_prod);
                for i in 0..per_prod {
                    sink.inbox.push(slab.take([i as u64, 1]));
                }
                std::mem::forget(slab); // drained and owned by consumer below
            });
        }
        let sink = Arc::clone(&hot_sink);
        s.spawn(move || {
            let mut got = 0usize;
            let layout = Layout::new::<WordNode>();
            while got < total_fanin {
                if let Some((retired, msg)) = unsafe { sink.inbox.pop() } {
                    unsafe {
                        (*sink.state.get())[0] = (*sink.state.get())[0].wrapping_add(msg[0]);
                        dealloc(retired.cast(), layout);
                    }
                    got += 1;
                }
            }
        });
    });
    let new_fi_ns = t0.elapsed().as_nanos() as f64 / total_fanin as f64;
    let new_fi_mops = total_fanin as f64 * 1000.0 / t0.elapsed().as_nanos() as f64;
    println!(
        "[PoC-5] 4->1 FanIn (400k msgs): Old={old_fi_mops:.2} M msg/s ({old_fi_ns:.1} ns/msg) | New={new_fi_mops:.2} M msg/s ({new_fi_ns:.1} ns/msg) | Speedup={:.2}x",
        new_fi_mops / old_fi_mops
    );
}

fn main() {
    println!("=== UCell Phase 0 Architecture PoC Benchmarks ===");
    bench_poc1(256, 2000);
    bench_poc1(1024, 500);
    bench_poc2(256, 2000);
    bench_poc3();
    bench_poc4();
    bench_poc5();
}

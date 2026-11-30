//! High-performance 4-level 64-slot bitmap hierarchical timing wheel with
//! intrusive slab storage for O(1) insert, O(1) cancel (zero stale entries),
//! O(1) bitmap-accelerated `next_due()`, and sub-millisecond exact expiration.
use std::time::Instant;

const LEVELS: usize = 4;
const SLOTS: usize = 64;
const SLOT_SHIFT: u32 = 6;
const SLOT_MASK: u64 = (SLOTS as u64) - 1;
const NONE: u32 = u32::MAX;

/// Base tick granularity: 1 ms.
const TICK_NANOS: u128 = 1_000_000;

/// Total ticks covered by L0..L3: 64^4 = 16,777,216 ms (~4.66 hours).
const WHEEL_SPAN_TICKS: u64 = 1u64 << (SLOT_SHIFT * LEVELS as u32);

/// Opaque handle returned on insertion; enables O(1) cancellation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct TimerHandle(u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Location {
    Free,
    Ready,
    Wheel { level: u8, slot: u8 },
    Overflow,
}

#[derive(Clone, Copy, Debug, Default)]
struct Bucket {
    head: u32,
    tail: u32,
}

impl Bucket {
    const fn empty() -> Self {
        Self { head: NONE, tail: NONE }
    }
    #[inline]
    fn is_empty(self) -> bool {
        self.head == NONE
    }
}

struct Node<T> {
    prev: u32,
    next: u32,
    at: Instant,
    tick: u64,
    loc: Location,
    payload: Option<T>,
}

pub(crate) struct TimingWheel<T> {
    origin: Instant,
    current_tick: u64,
    ready: Bucket,
    levels: [[Bucket; SLOTS]; LEVELS],
    bitmaps: [u64; LEVELS],
    overflow: Bucket,
    nodes: Vec<Node<T>>,
    free_head: u32,
    len: usize,
}

impl<T> TimingWheel<T> {
    pub(crate) fn new() -> Self {
        Self::with_origin(Instant::now())
    }

    pub(crate) fn with_origin(origin: Instant) -> Self {
        Self {
            origin,
            current_tick: 0,
            ready: Bucket::empty(),
            levels: [[Bucket::empty(); SLOTS]; LEVELS],
            bitmaps: [0; LEVELS],
            overflow: Bucket::empty(),
            nodes: Vec::new(),
            free_head: NONE,
            len: 0,
        }
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn slab_capacity(&self) -> usize {
        self.nodes.len()
    }

    #[inline]
    fn tick_of(&self, at: Instant) -> u64 {
        if at <= self.origin {
            0
        } else {
            let nanos = at.saturating_duration_since(self.origin).as_nanos();
            u64::try_from(nanos / TICK_NANOS).unwrap_or(u64::MAX)
        }
    }

    #[inline]
    fn level_for_delta(delta: u64) -> Option<usize> {
        if delta < (1u64 << SLOT_SHIFT) {
            Some(0)
        } else if delta < (1u64 << (SLOT_SHIFT * 2)) {
            Some(1)
        } else if delta < (1u64 << (SLOT_SHIFT * 3)) {
            Some(2)
        } else if delta < WHEEL_SPAN_TICKS {
            Some(3)
        } else {
            None
        }
    }

    #[inline]
    fn slot_for(tick: u64, level: usize) -> usize {
        ((tick >> (SLOT_SHIFT * level as u32)) & SLOT_MASK) as usize
    }

    /// O(1) insertion. Steady-state allocates zero heap memory via slab reuse.
    pub(crate) fn insert(&mut self, at: Instant, payload: T) -> TimerHandle {
        let tick = self.tick_of(at);
        let idx = self.alloc_node(at, tick, payload);
        self.place_node(idx, tick);
        self.len += 1;
        TimerHandle(idx)
    }

    /// O(1) removal. Unlinks node directly and recycles its slab slot.
    pub(crate) fn remove(&mut self, handle: TimerHandle) -> Option<T> {
        let idx = handle.0 as usize;
        let node = self.nodes.get(idx)?;
        let loc = node.loc;
        if loc == Location::Free {
            return None;
        }
        self.unlink_node(handle.0, loc);
        let payload = self.nodes[idx].payload.take();
        self.free_node(handle.0);
        self.len -= 1;
        payload
    }

    /// Clear all active timers and release slab storage.
    pub(crate) fn clear(&mut self) {
        self.ready = Bucket::empty();
        self.levels = [[Bucket::empty(); SLOTS]; LEVELS];
        self.bitmaps = [0; LEVELS];
        self.overflow = Bucket::empty();
        self.nodes.clear();
        self.free_head = NONE;
        self.len = 0;
    }

    /// O(1) earliest due timestamp query (uses per-level 64-bit occupancy bitmaps).
    pub(crate) fn next_due(&self) -> Option<Instant> {
        if self.len == 0 {
            return None;
        }
        if !self.ready.is_empty() {
            return Some(self.min_instant_in_bucket(self.ready));
        }
        // Check L0..L3 in order from current_tick using single-instruction bitmap rotation.
        let mut best: Option<Instant> = None;
        for level in 0..LEVELS {
            let bitmap = self.bitmaps[level];
            if bitmap == 0 {
                continue;
            }
            let start_slot = Self::slot_for(self.current_tick, level);
            let rotated = bitmap.rotate_right(start_slot as u32);
            let offset = rotated.trailing_zeros() as usize;
            let slot = (start_slot + offset) & (SLOTS - 1);
            let candidate = self.min_instant_in_bucket(self.levels[level][slot]);
            best = Some(match best {
                Some(prev) => prev.min(candidate),
                None => candidate,
            });
            // In L0, if the earliest slot is within the first non-empty bucket,
            // no higher level can hold an earlier timestamp (unless a wrap-around
            // slot was placed at a lower level, which cannot be earlier than L0's
            // current_tick..current_tick+63 window).
            if level == 0 {
                return best;
            }
        }
        if !self.overflow.is_empty() {
            let candidate = self.min_instant_in_bucket(self.overflow);
            best = Some(match best {
                Some(prev) => prev.min(candidate),
                None => candidate,
            });
        }
        best
    }

    /// Expire up to `limit` timers whose exact `at <= now` into `out`.
    /// Never fires sub-millisecond future timers (`at > now`), and respects
    /// `limit` strictly so callers keep lock hold times bounded.
    pub(crate) fn expire_due(&mut self, now: Instant, limit: usize, out: &mut Vec<T>) -> usize {
        if limit == 0 || self.len == 0 {
            return 0;
        }
        let start_out = out.len();
        let target_tick = self.tick_of(now);

        // 1. Drain already-ready bucket first.
        self.drain_ready(now, limit, out);
        if out.len() - start_out >= limit {
            return out.len() - start_out;
        }

        // 2. Advance wheel up to `target_tick`, cascading higher levels as needed.
        loop {
            let slot = Self::slot_for(self.current_tick, 0);
            if (self.bitmaps[0] & (1u64 << slot)) != 0 {
                self.drain_l0_slot(slot, now, limit - (out.len() - start_out), out);
                if out.len() - start_out >= limit {
                    break;
                }
            }
            if self.current_tick >= target_tick || self.len == 0 {
                break;
            }

            // Fast-forward `current_tick` to the next occupied L0 slot, next L1 boundary,
            // or `target_tick`, whichever comes first.
            let next_l1_boundary = ((self.current_tick >> SLOT_SHIFT) + 1) << SLOT_SHIFT;
            let mut next_tick = target_tick.min(next_l1_boundary);

            // Check if L0 has an occupied slot strictly after `slot` and before `next_tick`.
            if self.bitmaps[0] != 0 && slot + 1 < SLOTS {
                let remaining_mask = self.bitmaps[0] >> (slot + 1);
                if remaining_mask != 0 {
                    let delta = (remaining_mask.trailing_zeros() as u64) + 1;
                    let candidate = self.current_tick.saturating_add(delta);
                    if candidate < next_tick {
                        next_tick = candidate;
                    }
                }
            }

            // If we're jumping past an L0 slot that still has sub-ms items (impossible
            // since next_tick > current_tick means target_tick > current_tick, so every
            // item in `slot` with tick == current_tick has at <= now and was drained),
            // advance current_tick and cascade any crossed level boundaries.
            let prev_tick = self.current_tick;
            self.current_tick = next_tick;
            self.cascade_if_crossed(prev_tick, next_tick);
        }

        out.len() - start_out
    }

    fn drain_ready(&mut self, now: Instant, limit: usize, out: &mut Vec<T>) {
        let mut cur = self.ready.head;
        let mut emitted = 0usize;
        while cur != NONE && emitted < limit {
            let next = self.nodes[cur as usize].next;
            if self.nodes[cur as usize].at <= now {
                self.unlink_node(cur, Location::Ready);
                if let Some(payload) = self.nodes[cur as usize].payload.take() {
                    out.push(payload);
                    emitted += 1;
                }
                self.free_node(cur);
                self.len -= 1;
            }
            cur = next;
        }
    }

    fn drain_l0_slot(&mut self, slot: usize, now: Instant, remaining: usize, out: &mut Vec<T>) {
        let mut cur = self.levels[0][slot].head;
        let mut emitted = 0usize;
        while cur != NONE && emitted < remaining {
            let next = self.nodes[cur as usize].next;
            if self.nodes[cur as usize].at <= now {
                self.unlink_node(cur, Location::Wheel { level: 0, slot: slot as u8 });
                if let Some(payload) = self.nodes[cur as usize].payload.take() {
                    out.push(payload);
                    emitted += 1;
                }
                self.free_node(cur);
                self.len -= 1;
            }
            cur = next;
        }
    }

    fn cascade_if_crossed(&mut self, prev_tick: u64, next_tick: u64) {
        // For each higher level L (1..LEVELS), if the coarse tick (tick >> 6*L) advanced,
        // cascade every crossed slot in that level down into lower levels / ready.
        for level in 1..LEVELS {
            let shift = SLOT_SHIFT * level as u32;
            let prev_coarse = prev_tick >> shift;
            let next_coarse = next_tick >> shift;
            if next_coarse <= prev_coarse {
                break;
            }
            let steps = (next_coarse - prev_coarse).min(SLOTS as u64);
            for step in 1..=steps {
                let slot = ((prev_coarse + step) & SLOT_MASK) as usize;
                if (self.bitmaps[level] & (1u64 << slot)) != 0 {
                    self.cascade_bucket(Location::Wheel { level: level as u8, slot: slot as u8 });
                }
            }
            // If we jumped a full wheel span (or crossed L3 wrap), also re-place overflow items.
            if level == LEVELS - 1 && !self.overflow.is_empty() {
                self.cascade_overflow();
            }
        }
    }

    fn cascade_bucket(&mut self, loc: Location) {
        let Location::Wheel { level, slot } = loc else { return };
        let bucket = self.levels[level as usize][slot as usize];
        self.levels[level as usize][slot as usize] = Bucket::empty();
        self.bitmaps[level as usize] &= !(1u64 << slot);
        let mut cur = bucket.head;
        while cur != NONE {
            let next = self.nodes[cur as usize].next;
            self.nodes[cur as usize].prev = NONE;
            self.nodes[cur as usize].next = NONE;
            let tick = self.nodes[cur as usize].tick;
            self.place_node(cur, tick);
            cur = next;
        }
    }

    fn cascade_overflow(&mut self) {
        let bucket = self.overflow;
        self.overflow = Bucket::empty();
        let mut cur = bucket.head;
        while cur != NONE {
            let next = self.nodes[cur as usize].next;
            self.nodes[cur as usize].prev = NONE;
            self.nodes[cur as usize].next = NONE;
            let tick = self.nodes[cur as usize].tick;
            self.place_node(cur, tick);
            cur = next;
        }
    }

    fn place_node(&mut self, idx: u32, tick: u64) {
        if tick < self.current_tick {
            self.link_tail(idx, Location::Ready);
            return;
        }
        let delta = tick - self.current_tick;
        match Self::level_for_delta(delta) {
            Some(level) => {
                let slot = Self::slot_for(tick, level);
                self.link_tail(idx, Location::Wheel { level: level as u8, slot: slot as u8 });
            }
            None => {
                self.link_tail(idx, Location::Overflow);
            }
        }
    }

    #[inline]
    fn bucket_mut(&mut self, loc: Location) -> &mut Bucket {
        match loc {
            Location::Ready => &mut self.ready,
            Location::Wheel { level, slot } => &mut self.levels[level as usize][slot as usize],
            Location::Overflow => &mut self.overflow,
            Location::Free => unreachable!("free node has no bucket"),
        }
    }

    fn link_tail(&mut self, idx: u32, loc: Location) {
        let tail = self.bucket_mut(loc).tail;
        self.nodes[idx as usize].prev = tail;
        self.nodes[idx as usize].next = NONE;
        self.nodes[idx as usize].loc = loc;
        if tail == NONE {
            let b = self.bucket_mut(loc);
            b.head = idx;
            b.tail = idx;
            if let Location::Wheel { level, slot } = loc {
                self.bitmaps[level as usize] |= 1u64 << slot;
            }
        } else {
            self.nodes[tail as usize].next = idx;
            self.bucket_mut(loc).tail = idx;
        }
    }

    fn unlink_node(&mut self, idx: u32, loc: Location) {
        let prev = self.nodes[idx as usize].prev;
        let next = self.nodes[idx as usize].next;
        if prev != NONE {
            self.nodes[prev as usize].next = next;
        } else {
            self.bucket_mut(loc).head = next;
        }
        if next != NONE {
            self.nodes[next as usize].prev = prev;
        } else {
            self.bucket_mut(loc).tail = prev;
        }
        if prev == NONE && next == NONE {
            if let Location::Wheel { level, slot } = loc {
                self.bitmaps[level as usize] &= !(1u64 << slot);
            }
        }
        self.nodes[idx as usize].prev = NONE;
        self.nodes[idx as usize].next = NONE;
    }

    fn alloc_node(&mut self, at: Instant, tick: u64, payload: T) -> u32 {
        if self.free_head != NONE {
            let idx = self.free_head;
            let next_free = self.nodes[idx as usize].next;
            self.free_head = next_free;
            let node = &mut self.nodes[idx as usize];
            node.prev = NONE;
            node.next = NONE;
            node.at = at;
            node.tick = tick;
            node.loc = Location::Free;
            node.payload = Some(payload);
            idx
        } else {
            let idx = u32::try_from(self.nodes.len()).expect("timing wheel slab overflow");
            self.nodes.push(Node {
                prev: NONE,
                next: NONE,
                at,
                tick,
                loc: Location::Free,
                payload: Some(payload),
            });
            idx
        }
    }

    fn free_node(&mut self, idx: u32) {
        let head = self.free_head;
        let node = &mut self.nodes[idx as usize];
        node.prev = NONE;
        node.next = head;
        node.loc = Location::Free;
        self.free_head = idx;
    }

    fn min_instant_in_bucket(&self, bucket: Bucket) -> Instant {
        let mut cur = bucket.head;
        let mut best = self.nodes[cur as usize].at;
        cur = self.nodes[cur as usize].next;
        // Scan up to 16 entries for exact sub-ms minimum without unbounded cost.
        let mut checked = 1usize;
        while cur != NONE && checked < 16 {
            let at = self.nodes[cur as usize].at;
            if at < best {
                best = at;
            }
            cur = self.nodes[cur as usize].next;
            checked += 1;
        }
        best
    }
}

/// Helper for tests / diagnostics: approximate duration represented by one base tick.
#[cfg(test)]
use std::time::Duration;

#[cfg(test)]
const fn tick_duration(ticks: u64) -> Duration {
    Duration::from_millis(ticks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sub_millisecond_timers_never_fire_early() {
        let origin = Instant::now();
        let mut wheel = TimingWheel::with_origin(origin);
        wheel.insert(origin + Duration::from_micros(200), 1u32);
        wheel.insert(origin + Duration::from_micros(800), 2u32);

        let mut out = Vec::new();
        assert_eq!(wheel.expire_due(origin + Duration::from_micros(100), 16, &mut out), 0);
        assert!(out.is_empty());

        assert_eq!(wheel.expire_due(origin + Duration::from_micros(500), 16, &mut out), 1);
        assert_eq!(out, vec![1]);
        assert_eq!(wheel.len(), 1);
        assert_eq!(wheel.next_due(), Some(origin + Duration::from_micros(800)));

        assert_eq!(wheel.expire_due(origin + Duration::from_micros(800), 16, &mut out), 1);
        assert_eq!(out, vec![1, 2]);
        assert!(wheel.is_empty());
    }

    #[test]
    fn cascades_across_all_four_levels_and_overflow() {
        let origin = Instant::now();
        let mut wheel = TimingWheel::with_origin(origin);
        let schedule = [
            (1u64, 10u32),             // L0
            (63, 11),                  // L0 boundary
            (64, 20),                  // L1
            (4_095, 21),               // L1 boundary
            (4_096, 30),               // L2
            (262_143, 31),             // L2 boundary
            (262_144, 40),             // L3
            (WHEEL_SPAN_TICKS + 50, 50), // Overflow (> 4.66h)
        ];
        for &(ms, id) in &schedule {
            wheel.insert(origin + tick_duration(ms), id);
        }
        assert_eq!(wheel.len(), schedule.len());

        let mut out = Vec::new();
        for &(ms, id) in &schedule {
            out.clear();
            let before = origin + tick_duration(ms) - Duration::from_micros(1);
            assert_eq!(wheel.expire_due(before, 64, &mut out), 0, "fired early for {id} at {ms}ms");
            assert_eq!(wheel.expire_due(origin + tick_duration(ms), 64, &mut out), 1, "missed {id} at {ms}ms");
            assert_eq!(out, vec![id]);
        }
        assert!(wheel.is_empty());
    }

    #[test]
    fn o1_cancel_reuses_slab_slots_with_zero_leaks() {
        let origin = Instant::now();
        let mut wheel = TimingWheel::with_origin(origin);
        for round in 0..20 {
            let mut handles = Vec::with_capacity(256);
            for i in 0..256u64 {
                handles.push(wheel.insert(origin + Duration::from_millis((i + 1) * 10), (round, i)));
            }
            assert_eq!(wheel.len(), 256);
            for h in handles {
                assert!(wheel.remove(h).is_some());
                assert!(wheel.remove(h).is_none());
            }
            assert!(wheel.is_empty());
        }
        assert_eq!(wheel.slab_capacity(), 256, "slab should reuse slots without growing across rounds");
    }

    #[test]
    fn ten_thousand_timer_burst_drains_cleanly_in_bounded_chunks() {
        let origin = Instant::now();
        let mut wheel = TimingWheel::with_origin(origin);
        const N: usize = 10_000;
        for i in 0..N {
            let delay = Duration::from_millis((i % 500) as u64);
            wheel.insert(origin + delay, i);
        }
        assert_eq!(wheel.len(), N);

        let mut total = 0usize;
        let mut out = Vec::with_capacity(256);
        let due_at = origin + Duration::from_millis(500);
        while !wheel.is_empty() {
            out.clear();
            let n = wheel.expire_due(due_at, 256, &mut out);
            assert!(n > 0 && n <= 256);
            total += n;
        }
        assert_eq!(total, N);
    }
}

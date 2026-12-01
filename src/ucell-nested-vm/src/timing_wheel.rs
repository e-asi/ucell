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
pub(crate) struct TimerHandle(u64);
impl TimerHandle {
    #[inline]
    fn new(idx: u32, generation: u32) -> Self {
        Self((u64::from(generation) << 32) | u64::from(idx))
    }
    #[inline]
    fn index(self) -> usize {
        (self.0 & 0xFFFF_FFFF) as usize
    }
    #[inline]
    fn raw_idx(self) -> u32 {
        (self.0 & 0xFFFF_FFFF) as u32
    }
    #[inline]
    fn generation(self) -> u32 {
        (self.0 >> 32) as u32
    }
}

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
    generation: u32,
    at: Instant,
    tick: u64,
    loc: Location,
    payload: Option<T>,
}

/// Node-level work budget for a single `TimingWheel` sweep (`AUD-01`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct SweepBudget {
    pub max_scanned_nodes: usize,
    pub max_cascaded_nodes: usize,
    pub max_expired_nodes: usize,
}

impl Default for SweepBudget {
    fn default() -> Self {
        Self {
            max_scanned_nodes: 4096,
            max_cascaded_nodes: 1024,
            max_expired_nodes: 256,
        }
    }
}

pub(crate) struct TimingWheel<T> {
    origin: Instant,
    current_tick: u64,
    ready: Bucket,
    levels: [[Bucket; SLOTS]; LEVELS],
    bitmaps: [u64; LEVELS],
    overflow: Bucket,
    /// Interruptible queue of higher-level / overflow buckets awaiting cascade (`AUD-01`).
    /// Nodes remain in their original buckets until moved, so O(1) cancel & `next_due()` stay exact.
    pending_cascade: Vec<Location>,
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
            pending_cascade: Vec::new(),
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
        let generation = self.nodes[idx as usize].generation;
        self.place_node(idx, tick);
        self.len += 1;
        TimerHandle::new(idx, generation)
    }

    /// O(1) removal. Unlinks node directly and recycles its slab slot.
    pub(crate) fn remove(&mut self, handle: TimerHandle) -> Option<T> {
        let idx = handle.index();
        let node = self.nodes.get(idx)?;
        let loc = node.loc;
        if loc == Location::Free || node.generation != handle.generation() {
            return None;
        }
        let raw_idx = handle.raw_idx();
        self.unlink_node(raw_idx, loc);
        let payload = self.nodes[idx].payload.take();
        self.free_node(raw_idx);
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
        // For L0, `cur_slot` holds ticks at `current_tick`, so scan from `cur_slot`.
        // For L1..L3, `cur_slot` holds wrapped timers one full revolution ahead,
        // so scan from `(cur_slot + 1) & (SLOTS - 1)`.
        let mut best: Option<Instant> = None;
        for level in 0..LEVELS {
            let bitmap = self.bitmaps[level];
            if bitmap == 0 {
                continue;
            }
            let cur_slot = Self::slot_for(self.current_tick, level);
            let start_slot = if level == 0 {
                cur_slot
            } else {
                (cur_slot + 1) & (SLOTS - 1)
            };
            let rotated = bitmap.rotate_right(start_slot as u32);
            let offset = rotated.trailing_zeros() as usize;
            let slot = (start_slot + offset) & (SLOTS - 1);
            let candidate = self.min_instant_in_bucket(self.levels[level][slot]);
            best = Some(match best {
                Some(prev) => prev.min(candidate),
                None => candidate,
            });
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
        let budget = SweepBudget {
            max_scanned_nodes: 4096usize.max(limit.saturating_mul(4)),
            max_cascaded_nodes: 1024usize.max(limit.saturating_mul(2)),
            max_expired_nodes: limit,
        };
        self.expire_due_budgeted(now, budget, out)
    }

    pub(crate) fn expire_due_budgeted(
        &mut self,
        now: Instant,
        budget: SweepBudget,
        out: &mut Vec<T>,
    ) -> usize {
        let target_tick = self.tick_of(now);
        if self.len == 0 {
            if target_tick > self.current_tick {
                self.current_tick = target_tick;
            }
            self.pending_cascade.clear();
            return 0;
        }
        if budget.max_expired_nodes == 0 {
            return 0;
        }

        let start_out = out.len();
        let mut scanned = 0usize;
        let mut cascaded = 0usize;

        // 0. Resume any pending interrupted cascades before advancing `current_tick` (AUD-01).
        self.drain_pending_cascades(&mut cascaded, budget.max_cascaded_nodes);

        // 1. Drain already-ready bucket first.
        self.drain_ready(
            now,
            budget.max_expired_nodes,
            &mut scanned,
            budget.max_scanned_nodes,
            out,
        );
        if out.len() - start_out >= budget.max_expired_nodes
            || scanned >= budget.max_scanned_nodes
        {
            return out.len() - start_out;
        }

        // 2. Advance wheel up to `target_tick`, cascading higher levels within budget.
        let mut loop_steps = 0usize;
        const MAX_LOOP_STEPS_WITH_OUTPUT: usize = 512;
        loop {
            loop_steps += 1;
            if loop_steps > MAX_LOOP_STEPS_WITH_OUTPUT && out.len() > start_out {
                break;
            }
            if !self.pending_cascade.is_empty() {
                self.drain_pending_cascades(&mut cascaded, budget.max_cascaded_nodes);
                if !self.pending_cascade.is_empty() {
                    if !self.ready.is_empty() {
                        self.drain_ready(
                            now,
                            budget.max_expired_nodes - (out.len() - start_out),
                            &mut scanned,
                            budget.max_scanned_nodes,
                            out,
                        );
                    }
                    let slot = Self::slot_for(self.current_tick, 0);
                    if (self.bitmaps[0] & (1u64 << slot)) != 0
                        && out.len() - start_out < budget.max_expired_nodes
                        && scanned < budget.max_scanned_nodes
                    {
                        self.drain_l0_slot(
                            slot,
                            now,
                            budget.max_expired_nodes - (out.len() - start_out),
                            &mut scanned,
                            budget.max_scanned_nodes,
                            out,
                        );
                    }
                    if out.len() > start_out || cascaded >= budget.max_cascaded_nodes || scanned >= budget.max_scanned_nodes {
                        break;
                    }
                }
            }
            if !self.ready.is_empty() {
                self.drain_ready(
                    now,
                    budget.max_expired_nodes - (out.len() - start_out),
                    &mut scanned,
                    budget.max_scanned_nodes,
                    out,
                );
                if out.len() - start_out >= budget.max_expired_nodes
                    || scanned >= budget.max_scanned_nodes
                {
                    break;
                }
            }
            let slot = Self::slot_for(self.current_tick, 0);
            if (self.bitmaps[0] & (1u64 << slot)) != 0 {
                self.drain_l0_slot(
                    slot,
                    now,
                    budget.max_expired_nodes - (out.len() - start_out),
                    &mut scanned,
                    budget.max_scanned_nodes,
                    out,
                );
                if out.len() - start_out >= budget.max_expired_nodes
                    || scanned >= budget.max_scanned_nodes
                {
                    break;
                }
            }
            if self.current_tick >= target_tick || self.len == 0 {
                break;
            }

            let mut next_tick = target_tick;
            if self.bitmaps[0] != 0 {
                let first_slot = (slot + 1) & (SLOTS - 1);
                let offset = self.bitmaps[0].rotate_right(first_slot as u32).trailing_zeros() as u64;
                let candidate = self.current_tick.saturating_add(offset + 1);
                if candidate < next_tick {
                    next_tick = candidate;
                }
            }
            for level in 1..LEVELS {
                let bitmap = self.bitmaps[level];
                if bitmap == 0 {
                    continue;
                }
                let shift = SLOT_SHIFT * level as u32;
                let cur_slot = Self::slot_for(self.current_tick, level);
                let first_slot = (cur_slot + 1) & (SLOTS - 1);
                let offset = bitmap.rotate_right(first_slot as u32).trailing_zeros() as u64;
                let candidate = (self.current_tick >> shift)
                    .saturating_add(1)
                    .saturating_add(offset)
                    .checked_shl(shift)
                    .unwrap_or(u64::MAX);
                if candidate < next_tick {
                    next_tick = candidate;
                }
            }

            let prev_tick = self.current_tick;
            self.current_tick = next_tick;
            self.enqueue_crossed_cascades(prev_tick, next_tick);
            self.drain_pending_cascades(&mut cascaded, budget.max_cascaded_nodes);
            if !self.pending_cascade.is_empty() {
                if !self.ready.is_empty() {
                    self.drain_ready(
                        now,
                        budget.max_expired_nodes - (out.len() - start_out),
                        &mut scanned,
                        budget.max_scanned_nodes,
                        out,
                    );
                }
                let cur_slot = Self::slot_for(self.current_tick, 0);
                if (self.bitmaps[0] & (1u64 << cur_slot)) != 0
                    && out.len() - start_out < budget.max_expired_nodes
                    && scanned < budget.max_scanned_nodes
                {
                    self.drain_l0_slot(
                        cur_slot,
                        now,
                        budget.max_expired_nodes - (out.len() - start_out),
                        &mut scanned,
                        budget.max_scanned_nodes,
                        out,
                    );
                }
                if out.len() > start_out || scanned >= budget.max_scanned_nodes {
                    break;
                }
            }
        }

        out.len() - start_out
    }

    fn drain_ready(
        &mut self,
        now: Instant,
        limit: usize,
        scanned: &mut usize,
        max_scanned: usize,
        out: &mut Vec<T>,
    ) {
        let mut cur = self.ready.head;
        let mut emitted = 0usize;
        while cur != NONE && emitted < limit && *scanned < max_scanned {
            *scanned += 1;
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

    fn drain_l0_slot(
        &mut self,
        slot: usize,
        now: Instant,
        remaining: usize,
        scanned: &mut usize,
        max_scanned: usize,
        out: &mut Vec<T>,
    ) {
        let mut cur = self.levels[0][slot].head;
        let mut emitted = 0usize;
        while cur != NONE && emitted < remaining && *scanned < max_scanned {
            *scanned += 1;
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

    fn enqueue_crossed_cascades(&mut self, prev_tick: u64, next_tick: u64) {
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
                    let loc = Location::Wheel { level: level as u8, slot: slot as u8 };
                    if !self.pending_cascade.contains(&loc) {
                        self.pending_cascade.push(loc);
                    }
                }
            }
            if level == LEVELS - 1 && !self.overflow.is_empty() && !self.pending_cascade.contains(&Location::Overflow) {
                self.pending_cascade.push(Location::Overflow);
            }
        }
    }

    fn drain_pending_cascades(&mut self, cascaded: &mut usize, max_cascaded: usize) {
        while !self.pending_cascade.is_empty() && *cascaded < max_cascaded {
            let loc = self.pending_cascade[0];
            let finished = self.cascade_location_budgeted(loc, cascaded, max_cascaded);
            if finished {
                self.pending_cascade.remove(0);
            } else {
                break;
            }
        }
    }

    fn cascade_location_budgeted(
        &mut self,
        loc: Location,
        cascaded: &mut usize,
        max_cascaded: usize,
    ) -> bool {
        if loc == Location::Overflow {
            let mut kept_head = NONE;
            let mut kept_tail = NONE;
            while self.overflow.head != NONE && *cascaded < max_cascaded {
                let idx = self.overflow.head;
                self.unlink_node(idx, Location::Overflow);
                *cascaded += 1;
                let tick = self.nodes[idx as usize].tick;
                if tick >= self.current_tick && Self::level_for_delta(tick - self.current_tick).is_none() {
                    self.nodes[idx as usize].prev = kept_tail;
                    self.nodes[idx as usize].next = NONE;
                    self.nodes[idx as usize].loc = Location::Overflow;
                    if kept_tail == NONE {
                        kept_head = idx;
                    } else {
                        self.nodes[kept_tail as usize].next = idx;
                    }
                    kept_tail = idx;
                } else {
                    self.place_node(idx, tick);
                }
            }
            let finished = self.overflow.head == NONE;
            if kept_head != NONE {
                if self.overflow.head == NONE {
                    self.overflow.head = kept_head;
                    self.overflow.tail = kept_tail;
                } else {
                    let tail = self.overflow.tail;
                    self.nodes[tail as usize].next = kept_head;
                    self.nodes[kept_head as usize].prev = tail;
                    self.overflow.tail = kept_tail;
                }
            }
            return finished;
        }
        let Location::Wheel { level, slot } = loc else { return true };
        while self.levels[level as usize][slot as usize].head != NONE && *cascaded < max_cascaded {
            let idx = self.levels[level as usize][slot as usize].head;
            self.unlink_node(idx, loc);
            *cascaded += 1;
            let tick = self.nodes[idx as usize].tick;
            self.place_node(idx, tick);
        }
        self.levels[level as usize][slot as usize].is_empty()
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
                generation: 1,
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
        node.generation = node.generation.wrapping_add(1);
        if node.generation == 0 {
            node.generation = 1;
        }
        node.loc = Location::Free;
        self.free_head = idx;
    }

    fn min_instant_in_bucket(&self, bucket: Bucket) -> Instant {
        let mut cur = bucket.head;
        let mut best = self.nodes[cur as usize].at;
        cur = self.nodes[cur as usize].next;
        while cur != NONE {
            let at = self.nodes[cur as usize].at;
            if at < best {
                best = at;
            }
            cur = self.nodes[cur as usize].next;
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

    #[test]
    fn next_due_respects_higher_level_wrap_and_full_bucket_scan() {
        let mut wheel = TimingWheel::new();
        let base = wheel.origin;
        let mut out = Vec::new();
        // Advance current_tick to 65 (non-aligned L1 slot 1)
        let _ = wheel.insert(base + Duration::from_millis(65), 0u64);
        assert_eq!(wheel.expire_due(base + Duration::from_millis(65), 16, &mut out), 1);
        out.clear();

        // Insert a wrapped L1 timer (tick 4160 -> L1 slot 1 = current slot) and an earlier L1 timer (tick 130 -> L1 slot 2)
        let far = base + Duration::from_millis(4160);
        let near = base + Duration::from_millis(130);
        let _ = wheel.insert(far, 1);
        let _ = wheel.insert(near, 2);
        assert_eq!(wheel.next_due(), Some(near));

        // Insert 20 later timers into the same L1 bucket, then 1 earlier timer at index 21
        let earlier = base + Duration::from_millis(129);
        for i in 0..20u64 {
            let _ = wheel.insert(base + Duration::from_millis(150 + (i % 10)), 10 + i);
        }
        let _ = wheel.insert(earlier, 99);
        assert_eq!(wheel.next_due(), Some(earlier));
    }

    #[test]
    fn expire_due_fast_forwards_24h_in_o1_and_handle_generation_blocks_aba() {
        let mut wheel = TimingWheel::new();
        let base = wheel.origin;
        let h1 = wheel.insert(base + Duration::from_secs(10), 1u64);
        assert_eq!(wheel.remove(h1), Some(1));
        let h2 = wheel.insert(base + Duration::from_secs(86_400), 2u64);
        // Reused slab index must not be removable via stale handle h1
        assert_eq!(wheel.remove(h1), None);
        assert_eq!(wheel.len(), 1);

        let mut out = Vec::new();
        let fired = wheel.expire_due(base + Duration::from_secs(86_400), 16, &mut out);
        assert_eq!(fired, 1);
        assert_eq!(out, vec![2]);
        assert_eq!(wheel.remove(h2), None);
    }

    #[test]
    fn wrapped_l0_slot_and_earlier_l1_next_due_never_skipped() {
        let origin = Instant::now();
        let mut wheel = TimingWheel::with_origin(origin);
        let mut out = Vec::new();

        // Advance to tick 60
        wheel.expire_due(origin + Duration::from_millis(60), 64, &mut out);
        assert!(out.is_empty());

        // Insert due at tick 70 (L0 wrapped slot 6, since 70 & 63 == 6)
        wheel.insert(origin + Duration::from_millis(70), 70u64);
        // Jump straight to tick 80 — must NOT skip wrapped L0 slot 6!
        let fired = wheel.expire_due(origin + Duration::from_millis(80), 64, &mut out);
        assert_eq!(fired, 1);
        assert_eq!(out, vec![70u64]);

        // P1-01 case 1: L1 has earlier timer than L0
        let mut wheel2 = TimingWheel::with_origin(origin);
        wheel2.insert(origin + Duration::from_millis(64), 64u64); // goes to L1 slot 1
        out.clear();
        wheel2.expire_due(origin + Duration::from_millis(60), 64, &mut out);
        wheel2.insert(origin + Duration::from_millis(100), 100u64); // goes to L0 slot 36
        assert_eq!(wheel2.next_due(), Some(origin + Duration::from_millis(64)));

        // P1-01 case 2: >16 timers in same L0 slot, 20th is earliest sub-ms
        let mut wheel3 = TimingWheel::with_origin(origin);
        for i in 1..=20u64 {
            let offset_us = 500 - i * 10; // decreasing sub-ms offset, 20th is earliest
            wheel3.insert(origin + Duration::from_micros(offset_us), i);
        }
        assert_eq!(wheel3.next_due(), Some(origin + Duration::from_micros(300)));
    }

    #[test]
    fn randomized_differential_against_binary_heap() {
        use std::cmp::Reverse;
        use std::collections::{BinaryHeap, HashSet};

        let origin = Instant::now();
        let mut wheel = TimingWheel::with_origin(origin);
        let mut heap: BinaryHeap<Reverse<(Instant, u64)>> = BinaryHeap::new();
        let mut live: HashSet<u64> = HashSet::new();
        let mut handles: Vec<(u64, TimerHandle)> = Vec::new();

        let mut rng = 0x5eed_cafe_1234_5678u64;
        let mut next_rand = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };

        let mut now_us: u64 = 0;
        let mut next_id: u64 = 1;
        let mut wheel_out = Vec::new();

        for _step in 0..3000 {
            let action = next_rand() % 10;
            if action < 5 {
                // Insert with varied delays covering sub-ms, L0 wrap, L1, L2
                let delay_us = match next_rand() % 4 {
                    0 => next_rand() % 100_000,      // 0..100ms (L0 & wrap)
                    1 => next_rand() % 5_000_000,    // 0..5s (L1)
                    2 => next_rand() % 300_000_000,  // 0..300s (L2)
                    _ => next_rand() % 2_000,        // 0..2ms (sub-ms collisions)
                };
                let at = origin + Duration::from_micros(now_us.saturating_add(delay_us));
                let id = next_id;
                next_id += 1;
                let h = wheel.insert(at, id);
                heap.push(Reverse((at, id)));
                live.insert(id);
                handles.push((id, h));
            } else if action < 7 && !handles.is_empty() {
                // Cancel a random handle
                let idx = (next_rand() as usize) % handles.len();
                let (id, h) = handles.swap_remove(idx);
                let removed = wheel.remove(h);
                if live.remove(&id) {
                    assert_eq!(removed, Some(id));
                } else {
                    assert_eq!(removed, None);
                }
            } else {
                // Advance time by a random jump (0..250ms) and compare expired sets
                now_us = now_us.saturating_add(next_rand() % 250_000);
                let now = origin + Duration::from_micros(now_us);
                wheel_out.clear();
                loop {
                    let n = wheel.expire_due(now, 64, &mut wheel_out);
                    if n == 0 {
                        break;
                    }
                }
                let mut expected = Vec::new();
                while let Some(&Reverse((at, id))) = heap.peek() {
                    if !live.contains(&id) {
                        heap.pop();
                        continue;
                    }
                    if at <= now {
                        heap.pop();
                        live.remove(&id);
                        expected.push(id);
                    } else {
                        break;
                    }
                }
                wheel_out.sort_unstable();
                expected.sort_unstable();
                assert_eq!(wheel_out, expected, "mismatch at now_us={now_us}");
            }

            // Verify `next_due()` matches heap minimum at every single step
            let expected_next = loop {
                match heap.peek() {
                    Some(&Reverse((_, id))) if !live.contains(&id) => {
                        heap.pop();
                    }
                    Some(&Reverse((at, _))) => break Some(at),
                    None => break None,
                }
            };
            assert_eq!(wheel.next_due(), expected_next);
            assert_eq!(wheel.len(), live.len());
        }
    }

    #[test]
    fn aud01_work_budget_interrupts_large_cascade_and_resumes_without_loss() {
        let mut wheel = TimingWheel::new();
        let base = wheel.origin;
        // Put 2,000 timers all in the SAME L1 slot (100ms..150ms).
        for i in 0..2000usize {
            let at = base + Duration::from_millis(100 + (i as u64 % 50));
            wheel.insert(at, i);
        }
        let budget = SweepBudget {
            max_scanned_nodes: 256,
            max_cascaded_nodes: 128,
            max_expired_nodes: 100,
        };
        let mut fired = Vec::new();
        let mut rounds = 0usize;
        while !wheel.is_empty() && rounds < 200 {
            let before = fired.len();
            wheel.expire_due_budgeted(base + Duration::from_millis(200), budget, &mut fired);
            assert!(fired.len() - before <= budget.max_expired_nodes);
            rounds += 1;
        }
        assert!(wheel.is_empty(), "all 2000 timers must drain cleanly");
        assert_eq!(fired.len(), 2000);
        fired.sort_unstable();
        fired.dedup();
        assert_eq!(fired.len(), 2000, "no duplicate or lost timers across interrupted cascades");
    }

    #[test]
    fn aud01_empty_wheel_advances_current_tick() {
        let mut wheel: TimingWheel<u64> = TimingWheel::new();
        let base = wheel.origin;
        let mut out = Vec::new();
        assert_eq!(wheel.expire_due(base + Duration::from_millis(500), 16, &mut out), 0);
        assert!(wheel.current_tick >= 500);
    }
}

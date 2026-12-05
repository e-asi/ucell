//! Exact cancellable deadlines with O(1) hierarchical bitmap lookup, backed by
//! `cel_timer::wheel::HierarchicalWheel`.
pub(crate) use cel_timer::wheel::{HierarchicalWheel as TimingWheel, TimerHandle};

#[cfg(test)]
use std::time::{Duration, Instant};

#[cfg(test)]
const fn tick_duration(ticks: u64) -> Duration {
    Duration::from_millis(ticks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compaction_rebinds_live_timers_and_rejects_all_old_handles() {
        let mut timers = TimingWheel::new();
        let base = Instant::now();
        let handles: Vec<_> = (0..65_536)
            .map(|id| timers.insert(base + Duration::from_nanos(id % 8), id))
            .collect();
        for (id, &handle) in handles.iter().enumerate() {
            if id % 509 != 0 {
                assert_eq!(timers.remove(handle), Some(id as u64));
            }
        }
        let mut rebound = Vec::new();
        timers.compact_if_sparse(|id, handle| rebound.push((id, handle)));
        assert!(timers.slab_capacity() < 1024);
        assert_eq!(rebound.len(), timers.len());
        for handle in handles {
            assert_eq!(timers.remove(handle), None);
        }
        let mut expected = Vec::new();
        for (id, handle) in rebound {
            if id % 3 == 0 {
                assert_eq!(timers.remove(handle), Some(id));
            } else {
                expected.push(id);
            }
        }
        expected.sort_by_key(|&id| (id % 8, id));
        let mut fired = Vec::new();
        timers.expire_due(base + Duration::from_secs(1), usize::MAX, &mut fired);
        assert_eq!(fired, expected);
    }

    #[test]
    fn large_clear_preserves_generation_safety_across_reuse() {
        let mut timers = TimingWheel::new();
        let now = Instant::now();
        let mut old = timers.insert(now, 1);
        for _ in 0..100 {
            assert_eq!(timers.remove(old), Some(1));
            old = timers.insert(now, 1);
        }
        for _ in 0..8192 {
            timers.insert(now, 2);
        }
        timers.clear();
        assert_eq!(timers.slab_capacity(), 0);
        let live = timers.insert(now, 3);
        assert_eq!(timers.remove(old), None);
        assert_eq!(timers.remove(live), Some(3));
    }

    #[test]
    fn interleaved_equal_deadlines_preserve_fifo_after_cancellations_and_clear() {
        let now = Instant::now();
        let later = now + Duration::from_nanos(1);
        let mut timers = TimingWheel::new();
        let head = timers.insert(now, 0);
        timers.insert(now, 1);
        let tail = timers.insert(now, 2);
        let future = timers.insert(later, 3);
        timers.insert(now, 4);
        let last = timers.insert(now, 5);
        assert_eq!(timers.remove(head), Some(0));
        assert_eq!(timers.remove(tail), Some(2));
        assert_eq!(timers.remove(last), Some(5));
        timers.insert(now, 6);
        let mut out = Vec::new();
        assert_eq!(timers.expire_due(now, 2, &mut out), 2);
        assert_eq!(timers.expire_due(now, 2, &mut out), 1);
        assert_eq!(out, [1, 4, 6]);
        let cleared = timers.insert(later, 7);
        timers.insert(now, 8);
        timers.clear();
        assert_eq!(timers.next_due(), None);
        let live = timers.insert(later, 9);
        assert_eq!(timers.remove(future), None);
        assert_eq!(timers.remove(cleared), None);
        assert_eq!(timers.remove(live), Some(9));
    }

    #[test]
    fn sub_millisecond_timers_never_fire_early() {
        let origin = Instant::now();
        let mut wheel = TimingWheel::new();
        wheel.insert(origin + Duration::from_micros(200), 1u32);
        wheel.insert(origin + Duration::from_micros(800), 2u32);

        let mut out = Vec::new();
        assert_eq!(
            wheel.expire_due(origin + Duration::from_micros(100), 16, &mut out),
            0
        );
        assert!(out.is_empty());

        assert_eq!(
            wheel.expire_due(origin + Duration::from_micros(500), 16, &mut out),
            1
        );
        assert_eq!(out, vec![1]);
        assert_eq!(wheel.len(), 1);
        assert_eq!(wheel.next_due(), Some(origin + Duration::from_micros(800)));

        assert_eq!(
            wheel.expire_due(origin + Duration::from_micros(800), 16, &mut out),
            1
        );
        assert_eq!(out, vec![1, 2]);
        assert!(wheel.is_empty());
    }

    #[test]
    fn deadlines_at_former_wheel_boundaries_fire_exactly() {
        let origin = Instant::now();
        let mut wheel = TimingWheel::new();
        let schedule = [
            (1u64, 10u32),        // L0
            (63, 11),             // L0 boundary
            (64, 20),             // L1
            (4_095, 21),          // L1 boundary
            (4_096, 30),          // L2
            (262_143, 31),        // L2 boundary
            (262_144, 40),        // L3
            ((1 << 24) + 50, 50), // Overflow (> 4.66h)
        ];
        for &(ms, id) in &schedule {
            wheel.insert(origin + tick_duration(ms), id);
        }
        assert_eq!(wheel.len(), schedule.len());

        let mut out = Vec::new();
        for &(ms, id) in &schedule {
            out.clear();
            let before = origin + tick_duration(ms) - Duration::from_micros(1);
            assert_eq!(
                wheel.expire_due(before, 64, &mut out),
                0,
                "fired early for {id} at {ms}ms"
            );
            assert_eq!(
                wheel.expire_due(origin + tick_duration(ms), 64, &mut out),
                1,
                "missed {id} at {ms}ms"
            );
            assert_eq!(out, vec![id]);
        }
        assert!(wheel.is_empty());
    }

    #[test]
    fn cancellation_reuses_slab_slots() {
        let origin = Instant::now();
        let mut wheel = TimingWheel::new();
        for round in 0..20 {
            let mut handles = Vec::with_capacity(256);
            for i in 0..256u64 {
                handles
                    .push(wheel.insert(origin + Duration::from_millis((i + 1) * 10), (round, i)));
            }
            assert_eq!(wheel.len(), 256);
            for h in handles {
                assert!(wheel.remove(h).is_some());
                assert!(wheel.remove(h).is_none());
            }
            assert!(wheel.is_empty());
        }
        assert_eq!(
            wheel.slab_capacity(),
            256,
            "slab should reuse slots without growing across rounds"
        );
    }

    #[test]
    fn ten_thousand_timer_burst_drains_cleanly_in_bounded_chunks() {
        let origin = Instant::now();
        let mut wheel = TimingWheel::new();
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
    fn next_due_tracks_the_earliest_instant_after_removals() {
        let mut wheel = TimingWheel::new();
        let base = Instant::now();
        let mut out = Vec::new();
        let _ = wheel.insert(base + Duration::from_millis(65), 0u64);
        assert_eq!(
            wheel.expire_due(base + Duration::from_millis(65), 16, &mut out),
            1
        );
        out.clear();
        let far = base + Duration::from_millis(4160);
        let near = base + Duration::from_millis(130);
        let _ = wheel.insert(far, 1);
        let _ = wheel.insert(near, 2);
        assert_eq!(wheel.next_due(), Some(near));
        let earlier = base + Duration::from_millis(129);
        for i in 0..20u64 {
            let _ = wheel.insert(base + Duration::from_millis(150 + (i % 10)), 10 + i);
        }
        let _ = wheel.insert(earlier, 99);
        assert_eq!(wheel.next_due(), Some(earlier));
    }

    #[test]
    fn a_day_long_jump_preserves_generation_safety() {
        let mut wheel = TimingWheel::new();
        let base = Instant::now();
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
    fn earlier_and_sub_millisecond_deadlines_are_never_skipped() {
        let origin = Instant::now();
        let mut wheel = TimingWheel::new();
        let mut out = Vec::new();
        wheel.expire_due(origin + Duration::from_millis(60), 64, &mut out);
        assert!(out.is_empty());
        wheel.insert(origin + Duration::from_millis(70), 70u64);
        let fired = wheel.expire_due(origin + Duration::from_millis(80), 64, &mut out);
        assert_eq!(fired, 1);
        assert_eq!(out, vec![70u64]);
        let mut wheel2 = TimingWheel::new();
        wheel2.insert(origin + Duration::from_millis(64), 64u64);
        out.clear();
        wheel2.expire_due(origin + Duration::from_millis(60), 64, &mut out);
        wheel2.insert(origin + Duration::from_millis(100), 100u64);
        assert_eq!(wheel2.next_due(), Some(origin + Duration::from_millis(64)));
        let mut wheel3 = TimingWheel::new();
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
        let mut wheel = TimingWheel::new();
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
                let delay_us = match next_rand() % 4 {
                    0 => next_rand() % 100_000,     // 0..100ms (L0 & wrap)
                    1 => next_rand() % 5_000_000,   // 0..5s (L1)
                    2 => next_rand() % 300_000_000, // 0..300s (L2)
                    _ => next_rand() % 2_000,       // 0..2ms (sub-ms collisions)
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
    fn bounded_expiration_resumes_without_duplicates() {
        let mut wheel = TimingWheel::new();
        let base = Instant::now();
        for i in 0..2000usize {
            let at = base + Duration::from_millis(100 + (i as u64 % 50));
            wheel.insert(at, i);
        }
        let limit = 100;
        let mut fired = Vec::new();
        let mut rounds = 0usize;
        while !wheel.is_empty() && rounds < 200 {
            let before = fired.len();
            wheel.expire_due(base + Duration::from_millis(200), limit, &mut fired);
            assert!(fired.len() - before <= limit);
            rounds += 1;
        }
        assert!(wheel.is_empty(), "all 2000 timers must drain cleanly");
        assert_eq!(fired.len(), 2000);
        fired.sort_unstable();
        fired.dedup();
        assert_eq!(
            fired.len(),
            2000,
            "no duplicate or lost timers across bounded sweeps"
        );
    }

    #[test]
    fn long_horizon_cannot_starve_short_deadlines() {
        let base = Instant::now();
        let mut queue = TimingWheel::new();
        for _ in 0..1025 {
            queue.insert(base + Duration::from_secs(86400), 0);
        }
        let at = base + Duration::from_millis(262144);
        queue.insert(at, 1);
        let next = at + Duration::from_millis(1);
        queue.insert(next, 2);
        let mut out = Vec::new();
        queue.expire_due(at, 16, &mut out);
        assert_eq!(queue.next_due(), Some(next));
        queue.expire_due(next, 16, &mut out);
        assert_eq!(out, [1, 2]);
    }

    #[test]
    fn a_past_deadline_inserted_into_an_empty_queue_fires() {
        let mut wheel: TimingWheel<u64> = TimingWheel::new();
        let base = Instant::now();
        let mut out = Vec::new();
        assert_eq!(
            wheel.expire_due(base + Duration::from_millis(500), 16, &mut out),
            0
        );
        wheel.insert(base, 1);
        assert_eq!(
            wheel.expire_due(base + Duration::from_millis(500), 16, &mut out),
            1
        );
    }
}

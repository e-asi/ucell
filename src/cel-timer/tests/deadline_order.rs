use cel_timer::wheel::HierarchicalWheel;
use std::time::{Duration, Instant};

#[test]
fn old_overflow_and_new_near_deadlines_keep_global_order() {
    // Simulated time. No sleeps and no dependency on the host timer resolution.
    let base = Instant::now();
    let at = |ms| base + Duration::from_millis(ms);
    let span: u64 = 1 << 24;
    let mut wheel = HierarchicalWheel::new();
    wheel.insert(base, 0);
    wheel.insert(at(span + 10), 1);
    let mut out = Vec::new();
    assert_eq!(wheel.expire_due(base, 1, &mut out), 1);
    assert_eq!(out, [0]);
    assert_eq!(wheel.expire_due(at(span + 1), 1, &mut out), 0);
    wheel.insert(at(span + 20), 2);
    assert_eq!(wheel.next_due(), Some(at(span + 10)));
    assert_eq!(wheel.expire_due(at(span + 10), 1, &mut out), 1);
    assert_eq!(out, [0, 1]);
    assert_eq!(wheel.expire_due(at(span + 20), 1, &mut out), 1);
    assert_eq!(out, [0, 1, 2]);
    assert!(wheel.is_empty());
}

#[test]
fn polling_across_empty_spans_preserves_fifo_and_cancel_handles() {
    let base = Instant::now();
    let span = 1u64 << 24;
    let at = |ms| base + Duration::from_millis(ms);
    let mut wheel = HierarchicalWheel::new();
    wheel.insert(base, 0);
    let due = at(3 * span + 65) + Duration::from_micros(500);
    wheel.insert(due, 1);
    let cancelled = wheel.insert(due, 2);
    wheel.insert(at(5 * span), 4);
    let mut out = Vec::new();
    assert_eq!(wheel.expire_due(base, 1, &mut out), 1);
    for t in [span, 2 * span, 3 * span] {
        assert_eq!(wheel.expire_due(at(t), 1, &mut out), 0);
        assert_eq!(wheel.next_due(), Some(due));
    }
    wheel.insert(due, 3);
    assert_eq!(wheel.remove(cancelled), Some(2));
    assert_eq!(wheel.expire_due(at(3 * span + 65), 1, &mut out), 0);
    assert_eq!(wheel.expire_due(due, 1, &mut out), 1);
    assert_eq!(out, [0, 1]);
    assert_eq!(wheel.next_due(), Some(due));
    assert_eq!(wheel.expire_due(due, 1, &mut out), 1);
    assert_eq!(out, [0, 1, 3]);
    assert_eq!(wheel.next_due(), Some(at(5 * span)));
}

#[test]
fn descending_deadlines_cancellation_and_batched_delivery_match_reference() {
    let base = Instant::now();
    let mut wheel = HierarchicalWheel::new();
    let mut expected = Vec::new();
    for id in 0..513 {
        let due = base + Duration::from_nanos((512 - id) / 3);
        let h = wheel.insert(due, id);
        if id % 7 == 0 {
            assert_eq!(wheel.remove(h), Some(id));
            assert_eq!(wheel.remove(h), None);
        } else {
            expected.push((due, id));
        }
    }
    expected.sort_unstable();
    let mut out = Vec::new();
    for (due, id) in expected {
        assert_eq!(wheel.next_due(), Some(due));
        assert_eq!(wheel.expire_due(due, 1, &mut out), 1);
        assert_eq!(out.pop(), Some(id));
    }
    assert_eq!(wheel.next_due(), None);
}

#[test]
fn earliest_deadline_refreshes_after_cancel_expire_and_slot_reuse() {
    let base = Instant::now();
    let earlier = base + Duration::from_micros(96_001);
    let later = base + Duration::from_micros(96_002);
    let overflow = base + Duration::from_millis((1 << 24) + 10);
    let mut wheel = HierarchicalWheel::new();
    let anchor = wheel.insert(base, 0);
    wheel.insert(overflow, 5);
    assert_eq!(wheel.remove(anchor), Some(0));
    assert_eq!(wheel.next_due(), Some(overflow));

    wheel.insert(later, 4);
    let cancelled = wheel.insert(earlier, 1);
    wheel.insert(earlier, 2);
    assert_eq!(wheel.next_due(), Some(earlier));
    assert_eq!(wheel.remove(cancelled), Some(1));
    wheel.insert(earlier, 3);
    assert_eq!(wheel.remove(cancelled), None);

    let mut out = Vec::new();
    assert_eq!(
        wheel.expire_due(earlier - Duration::from_nanos(1), 1, &mut out),
        0
    );
    assert_eq!(wheel.next_due(), Some(earlier));
    assert_eq!(wheel.expire_due(earlier, 1, &mut out), 1);
    assert_eq!(wheel.next_due(), Some(earlier));
    assert_eq!(wheel.expire_due(earlier, 1, &mut out), 1);
    assert_eq!(wheel.next_due(), Some(later));
    assert_eq!(wheel.expire_due(overflow, 2, &mut out), 2);
    assert_eq!(out, [2, 3, 4, 5]);
    assert_eq!(wheel.next_due(), None);
}

#[test]
fn cascading_a_descending_bucket_preserves_handles_and_fifo() {
    let base = Instant::now();
    let start = base + Duration::from_millis(96);
    let mut wheel = HierarchicalWheel::new();
    let anchor = wheel.insert(base, usize::MAX);
    let mut handles = Vec::new();
    let mut expected = Vec::new();
    for id in 0..600 {
        let at = start + Duration::from_micros((199 - id / 3) as u64);
        let handle = wheel.insert(at, id);
        handles.push(handle);
        if id % 7 == 0 {
            assert_eq!(wheel.remove(handle), Some(id));
        } else {
            expected.push((at, id));
        }
    }
    assert_eq!(wheel.remove(anchor), Some(usize::MAX));
    assert_eq!(wheel.next_due(), Some(start));
    let mut out = Vec::new();
    // L1 has cascaded into L0 even though nothing is due yet.
    assert_eq!(
        wheel.expire_due(start - Duration::from_nanos(1), 1, &mut out),
        0
    );
    assert_eq!(wheel.remove(handles[598]), Some(598));
    assert_eq!(wheel.remove(handles[598]), None);
    assert_eq!(wheel.next_due(), Some(start));
    expected.retain(|&(_, id)| id != 598);
    expected.sort_unstable();
    for (at, id) in expected {
        assert_eq!(wheel.expire_due(at, 1, &mut out), 1);
        assert_eq!(out.pop(), Some(id));
    }
    assert!(wheel.is_empty());
}

#[test]
fn insertion_into_a_classified_bucket_invalidates_the_tail_shortcut() {
    let base = Instant::now();
    let at = |us: u64| base + Duration::from_micros(96_000 + us);
    let mut wheel = HierarchicalWheel::new();
    let anchor = wheel.insert(base, 0);
    wheel.insert(at(90), 90);
    wheel.insert(at(60), 60);
    let minimum = wheel.insert(at(30), 30);
    assert_eq!(wheel.remove(anchor), Some(0));
    assert_eq!(wheel.next_due(), Some(at(30))); // Classifies the descending chain.

    wheel.insert(at(70), 70);
    assert_eq!(wheel.remove(minimum), Some(30));
    assert_eq!(wheel.next_due(), Some(at(60))); // The tail is no longer the minimum.
    let mut out = Vec::new();
    assert_eq!(wheel.expire_due(at(90), 3, &mut out), 3);
    assert_eq!(out, [60, 70, 90]);
}

#[test]
fn cancel_successor_after_expiry_of_bucket_head() {
    let due = Instant::now();
    let mut wheel = HierarchicalWheel::new();
    let first = wheel.insert(due, 1);
    let second = wheel.insert(due, 2);
    wheel.insert(due, 3);

    let mut out = Vec::new();
    assert_eq!(wheel.expire_due(due, 1, &mut out), 1);
    assert_eq!(wheel.remove(first), None);
    assert_eq!(wheel.remove(second), Some(2));
    wheel.insert(due, 4);
    assert_eq!(wheel.next_due(), Some(due));
    assert_eq!(wheel.expire_due(due, 2, &mut out), 2);
    assert_eq!(out, [1, 3, 4]);
    assert_eq!(wheel.next_due(), None);
}

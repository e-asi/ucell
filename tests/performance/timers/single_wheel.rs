use crate::wheel::HierarchicalWheel;
use std::hint::black_box;
use std::time::{Duration, Instant};

const REQUESTS: usize = 2_000;

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThread() -> isize;
    fn SetThreadAffinityMask(thread: isize, mask: usize) -> usize;
    fn GetCurrentProcessorNumber() -> u32;
    fn GetActiveProcessorGroupCount() -> u16;
}

#[cfg(windows)]
pub fn run() {
    let cpu: u32 = std::env::args().nth(1).expect("CPU index").parse().unwrap();
    let operation = std::env::args().nth(2).unwrap_or_else(|| "admit".into());
    let reuse_slots = std::env::args()
        .nth(3)
        .is_some_and(|flag| flag == "--reuse-slots");
    assert!(matches!(
        operation.as_str(),
        "admit" | "insert" | "cancel" | "cancel-query" | "query" | "expire"
    ));
    assert!(!reuse_slots || operation == "insert");
    assert!(cpu < usize::BITS);
    unsafe {
        assert_eq!(GetActiveProcessorGroupCount(), 1);
        assert_ne!(SetThreadAffinityMask(GetCurrentThread(), 1usize << cpu), 0);
        assert_eq!(GetCurrentProcessorNumber(), cpu);
    }

    let base = Instant::now();
    let mut wheel = HierarchicalWheel::new();
    let anchor = wheel.insert(base, usize::MAX);
    let sentinel = wheel.insert(base + Duration::from_secs(60), usize::MAX);
    assert_eq!(wheel.remove(anchor), Some(usize::MAX));
    // All requests are in one level-1 bucket, in descending deadline order.
    let deadlines: Vec<_> = (0..REQUESTS)
        .rev()
        .map(|i| base + Duration::from_micros(96_000 + (i / 2) as u64))
        .collect();
    let mut handles = Vec::with_capacity(REQUESTS);
    if reuse_slots {
        for (id, &at) in deadlines.iter().enumerate() {
            handles.push(wheel.insert(at, id));
        }
        for (id, handle) in handles.drain(..).enumerate() {
            assert_eq!(wheel.remove(handle), Some(id));
        }
        assert!(wheel.slab_capacity() > REQUESTS);
    }
    let mut timer_control_ns = 0;
    let wall_ns = if matches!(operation.as_str(), "cancel-query" | "query" | "expire") {
        handles.extend(
            deadlines
                .iter()
                .enumerate()
                .map(|(id, &at)| wheel.insert(at, id)),
        );
        assert_eq!(wheel.next_due(), deadlines.last().copied());
        let sentinel_due = base + Duration::from_secs(60);
        let wall_ns = match operation.as_str() {
            "cancel-query" => cancel_and_query(&mut wheel, &handles, &deadlines, sentinel_due),
            "query" => {
                let (elapsed, control) = query_only(&mut wheel, &handles, &deadlines, sentinel_due);
                timer_control_ns = control;
                elapsed
            }
            _ => expire(&mut wheel, &deadlines),
        };
        assert_eq!(wheel.len(), 1);
        assert_eq!(wheel.remove(sentinel), Some(usize::MAX));
        wall_ns
    } else if operation == "cancel" {
        handles.extend(
            deadlines
                .iter()
                .enumerate()
                .map(|(id, &at)| wheel.insert(at, id)),
        );
        let mut cancelled = Vec::with_capacity(REQUESTS);
        let start = Instant::now();
        for handle in handles.iter().rev() {
            cancelled.push(wheel.remove(*handle));
        }
        let wall_ns = start.elapsed().as_nanos();
        assert!(cancelled
            .into_iter()
            .zip((0..REQUESTS).rev())
            .all(|(value, id)| value == Some(id)));
        assert!(handles.iter().all(|&handle| wheel.remove(handle).is_none()));
        assert_eq!(wheel.len(), 1);
        assert_eq!(wheel.remove(sentinel), Some(usize::MAX));
        wall_ns
    } else {
        let start = Instant::now();
        if operation == "insert" {
            for (id, &deadline) in deadlines.iter().enumerate() {
                handles.push(wheel.insert(deadline, id));
            }
        } else {
            for (id, &deadline) in deadlines.iter().enumerate() {
                // Same deadline check and insertion as TimerService admission.
                let earlier = wheel.next_due().is_none_or(|first| deadline < first);
                black_box(earlier);
                handles.push(wheel.insert(deadline, id));
            }
        }
        let wall_ns = start.elapsed().as_nanos();
        verify_insertions(&mut wheel, &deadlines, &handles, sentinel);
        wall_ns
    };
    assert_eq!(unsafe { GetCurrentProcessorNumber() }, cpu);
    assert!(wheel.is_empty());
    assert_eq!(wheel.next_due(), None);
    println!("{{\"cpu\":{cpu},\"operation\":\"{operation}\",\"reuse_slots\":{reuse_slots},\"requests\":{REQUESTS},\"wall_ns\":{wall_ns},\"timer_control_ns\":{timer_control_ns},\"ns_per_request\":{:.3},\"verified\":true}}",
        wall_ns as f64 / REQUESTS as f64);
}

fn cancel_and_query(
    wheel: &mut HierarchicalWheel<usize>,
    handles: &[crate::wheel::TimerHandle],
    deadlines: &[Instant],
    sentinel_due: Instant,
) -> u128 {
    let mut observed = Vec::with_capacity(REQUESTS);
    let start = Instant::now();
    for &handle in handles.iter().rev() {
        let removed = wheel.remove(handle);
        observed.push((removed, wheel.next_due()));
    }
    let wall_ns = start.elapsed().as_nanos();
    for ((removed, next), id) in observed.into_iter().zip((0..REQUESTS).rev()) {
        assert_eq!(removed, Some(id));
        let expected = id.checked_sub(1).map_or(sentinel_due, |i| deadlines[i]);
        assert_eq!(next, Some(expected));
    }
    wall_ns
}

// Isolate next_due by timing each call. Report the measurement control
// separately because its cost can be comparable to the optimized query.
fn query_only(
    wheel: &mut HierarchicalWheel<usize>,
    handles: &[crate::wheel::TimerHandle],
    deadlines: &[Instant],
    sentinel_due: Instant,
) -> (u128, u128) {
    let mut elapsed = 0;
    let mut control = 0;
    for (id, &handle) in handles.iter().enumerate().rev() {
        assert_eq!(wheel.remove(handle), Some(id));
        let expected = Some(id.checked_sub(1).map_or(sentinel_due, |i| deadlines[i]));
        let start = Instant::now();
        let observed = black_box(wheel.next_due());
        elapsed += start.elapsed().as_nanos();
        let start = Instant::now();
        black_box(expected);
        control += start.elapsed().as_nanos();
        assert_eq!(observed, expected);
    }
    (elapsed, control)
}

fn expire(wheel: &mut HierarchicalWheel<usize>, deadlines: &[Instant]) -> u128 {
    let mut fired = Vec::with_capacity(REQUESTS);
    let start = Instant::now();
    for &deadline in deadlines.iter().rev() {
        wheel.expire_due(deadline, 1, &mut fired);
    }
    let wall_ns = start.elapsed().as_nanos();
    let mut expected: Vec<_> = (0..REQUESTS).collect();
    expected.sort_unstable_by_key(|&id| (deadlines[id], id));
    assert_eq!(fired, expected);
    wall_ns
}

fn verify_insertions(
    wheel: &mut HierarchicalWheel<usize>,
    deadlines: &[Instant],
    handles: &[crate::wheel::TimerHandle],
    sentinel: crate::wheel::TimerHandle,
) {
    assert_eq!(wheel.len(), REQUESTS + 1);
    assert_eq!(wheel.remove(sentinel), Some(usize::MAX));

    // Verify cache refreshes after cancellation and each bounded expiry.
    let mut fired = Vec::with_capacity(REQUESTS);
    for ids in (0..REQUESTS).step_by(2).rev() {
        assert_eq!(wheel.remove(handles[ids]), Some(ids));
        assert_eq!(wheel.next_due(), Some(deadlines[ids + 1]));
        if ids > 0 {
            assert_eq!(
                wheel.expire_due(deadlines[ids + 1] - Duration::from_nanos(1), 1, &mut fired),
                0
            );
        }
        assert_eq!(wheel.expire_due(deadlines[ids + 1], 1, &mut fired), 1);
        assert_eq!(fired.pop(), Some(ids + 1));
    }
}

#[cfg(not(windows))]
pub fn run() {
    panic!("this driver records Windows physical-core affinity");
}

//! Fixed single-core round through the production clock and callback paths.
#[cfg(windows)]
mod windows {
    use cel_code_lifetime::CodeImage;
    use cel_nested_vm::wait_registry::{WaitEvent, WaitRegistry, WaitSource, WaitTicket, Wake};
    use cel_nested_vm::wait_timer::TimerDriver;
    use cel_scheduler::{Runnable, Scheduler};
    use cel_timer::TimerService;
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{mpsc, Arc, OnceLock, Weak};
    use std::time::{Duration, Instant};

    const REQUESTS: usize = 2_000;
    const CANCEL_PROBES: usize = 64;
    const RACE_PROBES: u64 = 32;
    const SAMPLE_DELAY: Duration = Duration::from_millis(2);
    const RECEIVE_TIMEOUT: Duration = Duration::from_secs(1);

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GetCurrentProcessorNumber() -> u32;
        fn GetActiveProcessorGroupCount() -> u16;
        fn SetProcessAffinityMask(process: *mut c_void, mask: usize) -> i32;
        fn GetProcessAffinityMask(
            process: *mut c_void,
            mask: *mut usize,
            system: *mut usize,
        ) -> i32;
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Event {
        Timer,
        Cancelled,
    }

    struct Delivery {
        id: u64,
        at: Instant,
        event: Event,
    }

    struct Scheduled<K> {
        handle: K,
        earliest_due: Instant,
        latest_due: Instant,
    }

    struct WaitJob {
        waits: Weak<WaitRegistry>,
        ticket: OnceLock<WaitTicket>,
        id: u64,
        cpu: u32,
        activations: Arc<AtomicUsize>,
        sender: mpsc::Sender<Delivery>,
    }

    impl Runnable for WaitJob {
        fn run(&self, _: usize) -> bool {
            self.activations.fetch_add(1, Ordering::Relaxed);
            let ticket = *self.ticket.wait();
            assert_eq!(unsafe { GetCurrentProcessorNumber() }, self.cpu);
            if let Some(delivery) = self
                .waits
                .upgrade()
                .and_then(|waits| waits.take_ready(ticket))
            {
                assert_eq!(delivery.source, WaitSource::Timer(self.id));
                let at = Instant::now();
                let event = match delivery.event {
                    WaitEvent::Timer => Event::Timer,
                    WaitEvent::Cancelled => Event::Cancelled,
                    other => panic!("unexpected wait event {other:?}"),
                };
                self.sender
                    .send(Delivery {
                        id: self.id,
                        at,
                        event,
                    })
                    .unwrap();
            }
            false
        }
    }

    fn signed_ns(observed: Instant, due: Instant) -> i64 {
        if let Some(late) = observed.checked_duration_since(due) {
            i64::try_from(late.as_nanos()).unwrap()
        } else {
            -i64::try_from((due - observed).as_nanos()).unwrap()
        }
    }

    fn receive(
        receiver: &mpsc::Receiver<Delivery>,
        id: u64,
        event: Event,
        timeout: Duration,
    ) -> Instant {
        let received = receiver.recv_timeout(timeout).expect("missing delivery");
        assert_eq!((received.id, received.event), (id, event));
        received.at
    }

    fn expiry_error<K>(scheduled: &Scheduled<K>, observed: Instant) -> (i64, i64) {
        let lower = signed_ns(observed, scheduled.latest_due);
        let upper = signed_ns(observed, scheduled.earliest_due);
        assert!(
            upper >= 0,
            "timer fired before its earliest possible deadline"
        );
        (lower, upper)
    }

    fn exercise<K: Copy>(
        path: &str,
        cpu: u32,
        mut schedule: impl FnMut(u64, Duration, mpsc::Sender<Delivery>) -> Scheduled<K>,
        cancel: impl Fn(K) -> bool,
        discard: impl Fn(K) -> bool,
        cancellation_notifies: bool,
    ) -> usize {
        let (sender, receiver) = mpsc::channel();
        // Leave the long timer pending while inserting an earlier deadline.
        let far = schedule(0, Duration::from_secs(60), sender.clone());
        std::thread::sleep(Duration::from_millis(25));
        let early = schedule(1, Duration::from_millis(5), sender.clone());
        let at = receive(&receiver, 1, Event::Timer, Duration::from_millis(500));
        let (early_lo, early_hi) = expiry_error(&early, at);
        assert!(early_lo >= 0, "could not prove the wake probe was on time");

        for id in 2..2 + CANCEL_PROBES as u64 {
            let pending = schedule(id, Duration::from_millis(30), sender.clone());
            assert!(cancel(pending.handle));
            if cancellation_notifies {
                receive(&receiver, id, Event::Cancelled, RECEIVE_TIMEOUT);
            }
            assert!(!cancel(pending.handle));
        }
        let silent_id = 2 + CANCEL_PROBES as u64;
        let silent = schedule(silent_id, Duration::from_millis(30), sender.clone());
        assert!(discard(silent.handle));
        assert!(!discard(silent.handle));
        let mut race_cancellations = 0;
        for id in silent_id + 1..silent_id + 1 + RACE_PROBES {
            let pending = schedule(id, Duration::ZERO, sender.clone());
            if cancel(pending.handle) {
                race_cancellations += 1;
                if cancellation_notifies {
                    receive(&receiver, id, Event::Cancelled, RECEIVE_TIMEOUT);
                }
            } else {
                let at = receive(&receiver, id, Event::Timer, RECEIVE_TIMEOUT);
                expiry_error(&pending, at);
            }
            assert!(!cancel(pending.handle));
        }
        // The later delivered timer witnesses that all cancelled deadlines passed.
        let fence_id = silent_id + 1 + RACE_PROBES;
        let fence = schedule(fence_id, Duration::from_millis(50), sender.clone());
        let at = receive(&receiver, fence_id, Event::Timer, RECEIVE_TIMEOUT);
        assert!(expiry_error(&fence, at).0 >= 0);
        assert!(matches!(
            receiver.try_recv(),
            Err(mpsc::TryRecvError::Empty)
        ));

        let mut error_lower_ns = Vec::with_capacity(REQUESTS);
        let mut error_upper_ns = Vec::with_capacity(REQUESTS);
        for id in fence_id + 1..fence_id + 1 + REQUESTS as u64 {
            let pending = schedule(id, SAMPLE_DELAY, sender.clone());
            let at = receive(&receiver, id, Event::Timer, RECEIVE_TIMEOUT);
            let (lower, upper) = expiry_error(&pending, at);
            error_lower_ns.push(lower);
            error_upper_ns.push(upper);
        }
        assert!(discard(far.handle));
        assert!(matches!(
            receiver.try_recv(),
            Err(mpsc::TryRecvError::Empty)
        ));
        assert_eq!(unsafe { GetCurrentProcessorNumber() }, cpu);

        println!(
            concat!(
                r#"{{"path":"{}","cpu":{},"requests":{},"delay_ns":{},"#,
                r#""earlier_lower_ns":{},"earlier_upper_ns":{},"cancel_successes":{},"#,
                r#""cancel_notifications":{},"silent_discards":1,"race_probes":{},"race_cancelled":{},"#,
                r#""lower_ns":{:?},"upper_ns":{:?},"verified":true}}"#
            ),
            path,
            cpu,
            REQUESTS,
            SAMPLE_DELAY.as_nanos(),
            early_lo,
            early_hi,
            CANCEL_PROBES,
            if cancellation_notifies {
                CANCEL_PROBES
            } else {
                0
            },
            RACE_PROBES,
            race_cancellations,
            error_lower_ns,
            error_upper_ns
        );
        REQUESTS + 2 + RACE_PROBES as usize
            - if cancellation_notifies {
                0
            } else {
                race_cancellations
            }
            + if cancellation_notifies {
                CANCEL_PROBES
            } else {
                0
            }
    }

    fn registry_path(cpu: u32) {
        let mut scheduler = Scheduler::new(1, 64);
        let waits = Arc::new(WaitRegistry::new(scheduler.handle(), 4).unwrap());
        let image = Arc::new(CodeImage::new(1, [0; 32], 1, ()));
        let activations = Arc::new(AtomicUsize::new(0));
        let mut driver = TimerDriver::start(&waits, Duration::from_millis(5), 256).unwrap();
        let expected_activations = exercise(
            "wait_registry",
            cpu,
            |id, delay, sender| {
                let job = Arc::new(WaitJob {
                    waits: Arc::downgrade(&waits),
                    ticket: OnceLock::new(),
                    id,
                    cpu,
                    activations: activations.clone(),
                    sender,
                });
                let due = Instant::now() + delay;
                let handle = waits
                    .register_timer(id, image.clone(), job.clone(), due, None)
                    .unwrap();
                job.ticket.set(handle).unwrap();
                Scheduled {
                    handle,
                    earliest_due: due,
                    latest_due: due,
                }
            },
            |ticket| matches!(waits.cancel(ticket), Ok(Wake::Scheduled)),
            |ticket| waits.discard(ticket),
            true,
        );
        assert_eq!(waits.stats().registered, 0);
        assert_eq!(waits.stats().deadline_entries, 0);
        driver.stop();
        scheduler.shutdown();
        assert_eq!(activations.load(Ordering::Relaxed), expected_activations);
    }

    fn service_path(cpu: u32) {
        let mut service = TimerService::start(4);
        exercise(
            "timer_service",
            cpu,
            |id, delay, sender| {
                // The service translates a relative delay internally between
                // these two samples. Keep both lateness bounds.
                let before = Instant::now();
                let handle = service
                    .schedule(delay, move || {
                        let at = Instant::now();
                        assert_eq!(unsafe { GetCurrentProcessorNumber() }, cpu);
                        sender
                            .send(Delivery {
                                id,
                                at,
                                event: Event::Timer,
                            })
                            .unwrap();
                    })
                    .unwrap();
                let after = Instant::now();
                Scheduled {
                    handle,
                    earliest_due: before + delay,
                    latest_due: after + delay,
                }
            },
            |handle| service.cancel(handle),
            |handle| service.cancel(handle),
            false,
        );
        assert_eq!(service.pending(), 0);
        service.shutdown();
    }

    pub fn run() {
        let mut args = std::env::args().skip(1);
        let cpu: u32 = args.next().expect("CPU index").parse().unwrap();
        let path = args.next().expect("wait_registry or timer_service");
        assert!(args.next().is_none() && cpu < usize::BITS);
        let desired = 1usize << cpu;
        let (mut mask, mut system) = (0, 0);
        unsafe {
            assert_eq!(GetActiveProcessorGroupCount(), 1);
            let process = GetCurrentProcess();
            assert_ne!(SetProcessAffinityMask(process, desired), 0);
            assert_ne!(GetProcessAffinityMask(process, &mut mask, &mut system), 0);
            assert_eq!(mask, desired);
        }
        match path.as_str() {
            "wait_registry" => registry_path(cpu),
            "timer_service" => service_path(cpu),
            _ => panic!("unknown timing path"),
        }
    }
}

#[cfg(windows)]
fn main() {
    windows::run();
}

#[cfg(not(windows))]
fn main() {
    panic!("this benchmark pins the Windows process to one CPU");
}

use super::*;
use crate::{NodeId, RemoteActor};
use std::{net::TcpListener, thread};
use std::collections::HashSet;
fn identity(name: &str, value: u8) -> NodeIdentity {
    NodeIdentity::new(
        NodeName::parse(name).unwrap(),
        NodeId([value; 16]),
        u64::from(value),
    )
    .unwrap()
}
fn pair(
    peer: &NodeIdentity,
    local: &NodeIdentity,
    timeout: Duration,
) -> (PeerConnection, Arc<PeerConnection>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let options = PeerOptions {
        policy: TransportPolicy::Cookie,
        cookie: Some(Cookie::new(b"reactor-fixture-cookie").unwrap()),
        read_timeout: timeout,
        ..Default::default()
    };
    let (a, b, options2) = (local.clone(), peer.clone(), options.clone());
    let accepted = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        PeerConnection::accept(stream, a, b, options2).unwrap()
    });
    let connected = PeerConnection::connect(
        TcpStream::connect(address).unwrap(),
        peer.clone(),
        local.clone(),
        options,
    )
    .unwrap();
    (connected, Arc::new(accepted.join().unwrap()))
}
fn message(origin: &NodeIdentity, peer: &NodeIdentity) -> Message {
    Message {
        origin: origin.id,
        destination: RemoteActor {
            owner: peer.id,
            owner_epoch: peer.incarnation,
            slot: 1,
            generation: 1,
        },
        type_id: 7,
        wire_version: 1,
        request_id: 1,
        flags: 0,
        payload: b"whole-message".to_vec(),
    }
}
#[test]
fn rejected_async_submission_preserves_payload_and_completion_for_retry(){
    let a=identity("a@localhost",1);let b=identity("b@localhost",2);
    let (_raw,connection)=pair(&a,&b,Duration::from_secs(1));connection.enable_actor_stream().unwrap();
    let mut reactor=Reactor::new().unwrap();let handle=reactor.handle();handle.adopt(1,Arc::clone(&connection)).unwrap();
    // Fill only the command queue, before the owner polls. Dummy writes have
    // no matching lease and therefore cannot touch the established socket.
    for _ in 0..4096{
        let (ack,_)=mpsc::sync_channel(1);
        let command=Command::Write{peer:a.name.clone(),id:999,write:PendingWrite{
            frames:Frames::new(0),deadline:Instant::now()+Duration::from_secs(2),ack:Ack::Channel(ack),queued_at:crate::perf::Marker::new(),completed:Receipts::default(),written:0,completed_bytes:0,_permit:BufferPermit::reserve(&handle.control.send_bytes,0).unwrap(),_flight:None,
        }};
        if handle.control.sender.try_send(command).is_err(){break;}
    }
    let mut request=message(&b,&a);request.payload=vec![7;1024];let allocation=request.payload.as_ptr();
    let (done,completed)=mpsc::sync_channel(1);
    let ack=Ack::Callback(Box::new(move|result|{let _=done.try_send(result);}));
    let rejected=connection.submit_batch_owned(vec![request],ack).unwrap_err();
    assert!(matches!(rejected.failure.error,TransportError::Backpressure(Backpressure::Allocation)));
    assert!(rejected.failure.completed.is_empty()&&!rejected.failure.partial);
    assert_eq!(rejected.messages[0].payload.as_ptr(),allocation);assert_eq!(rejected.messages[0].payload,vec![7;1024]);
    assert!(completed.try_recv().is_err());
    reactor.poll(Duration::ZERO).unwrap();
    assert!(connection.submit_batch_owned(rejected.messages,rejected.ack).is_ok());
    let until=Instant::now()+Duration::from_secs(2);
    let receipts=loop{
        if let Ok(result)=completed.try_recv(){break result.unwrap();}
        assert!(Instant::now()<until);reactor.poll(Duration::from_millis(10)).unwrap();
    };
    assert_eq!(receipts.len(),1);assert_eq!(receipts[0].message_bytes,1024);
    assert_eq!(handle.stats().send_bytes,0);
}
#[test]
fn actor_stream_writes_native_payload_without_message_header_or_mac(){
    let a=identity("a@localhost",1);let b=identity("b@localhost",2);
    let (mut raw,connection)=pair(&a,&b,Duration::from_secs(1));
    connection.enable_actor_stream().unwrap();
    let mut reactor=Reactor::new().unwrap();reactor.handle().adopt(1,Arc::clone(&connection)).unwrap();
    let mut request=message(&b,&a);request.payload=b"CELACT06-native-payload".to_vec();
    let expected=request.payload.clone();
    let sender=thread::spawn(move||connection.send_batch_owned(vec![request]));
    let until=Instant::now()+Duration::from_secs(2);
    while !sender.is_finished(){assert!(Instant::now()<until);reactor.poll(Duration::from_millis(10)).unwrap();}
    let receipts=sender.join().unwrap().unwrap();
    assert_eq!(receipts[0].message_bytes,expected.len());
    assert_eq!(receipts[0].wire_bytes,FRAME_PREFIX+ENVELOPE+expected.len());
    let mut prefix=[0;4];support::read_exact(&mut raw.control,&mut prefix,until,Operation::Receive,0).unwrap();
    let mut body=vec![0;u32::from_le_bytes(prefix) as usize];
    support::read_exact(&mut raw.control,&mut body,until,Operation::Receive,4).unwrap();
    assert_eq!(support::frame_payload_profile(&body,raw.info.key,true).unwrap(),expected);
    assert!(matches!(support::frame_payload(&body,raw.info.key),Err(TransportError::Rejected(RejectReason::Flags))));
    drop(reactor);raw.close().unwrap();
}
#[test]
fn a_partial_frame_cannot_block_other_peers_or_reset_its_deadline() {
    let host = identity("host@localhost", 1);
    let a = identity("a@localhost", 2);
    let b = identity("b@localhost", 3);
    let c = identity("c@localhost", 4);
    let (raw, partial) = pair(&a, &host, Duration::from_millis(100));
    let (good, healthy) = pair(&b, &host, Duration::from_millis(100));
    let (last, closing) = pair(&c, &host, Duration::from_millis(100));
    let mut reactor = Reactor::new().unwrap();
    for (id, connection) in [(1, partial), (2, healthy), (3, closing)] {
        connection.enable_credit_stream().unwrap();
        reactor.handle().adopt(id, connection).unwrap();
    }
    raw.control.try_clone().unwrap().write_all(&[1, 0]).unwrap();
    good.send(&message(&b, &host)).unwrap();
    last.send(&message(&c, &host)).unwrap();
    last.close().unwrap();
    let at = Instant::now() + Duration::from_secs(2);
    let (mut messages, mut timed_out) = (HashSet::new(), false);
    while !timed_out || messages.len() < 2 {
        assert!(Instant::now() < at);
        for event in reactor.poll(Duration::from_millis(20)).unwrap() {
            match event {
                Event::Message { id, message, .. } => {
                    assert_eq!(message.payload, b"whole-message");
                    messages.insert(id);
                }
                Event::Closed {
                    id: 1,
                    error: TransportError::Timeout { transferred: 2, .. },
                    ..
                } => timed_out = true,
                Event::Closed { id: 3, .. } => {}
                Event::Closed { error, .. } => panic!("unexpected peer failure: {error}"),
                Event::Actor { .. } => panic!("unexpected Actor profile on generic connection"),
            }
        }
    }
    assert_eq!(reactor.handle().stats().active, 1);
    assert_eq!(reactor.handle().stats().receive_bytes, 0);
    // Idle sessions use the RPC heartbeat. Only partial frames have read deadlines.
    assert!(reactor.poll(Duration::from_millis(120)).unwrap().is_empty());
    assert_eq!(reactor.handle().stats().active, 1);
}
#[test]
fn partial_batch_failures_report_only_the_complete_prefix() {
    let key = SessionKey {
        local_nonce: 1,
        peer_nonce: 2,
        local_incarnation: 3,
        peer_incarnation: 4,
    };
    // Three frames of 5/7/4 bytes; every possible partial prefix is checked.
    for written in 0..=16 {
        let (sender, receiver) = mpsc::sync_channel(1);
        let used = Arc::new(AtomicUsize::new(0));
        let mut write = PendingWrite {
            frames: [5, 7, 4]
                .into_iter()
                .map(|length| Frame {
                    prefix: FramePrefix::Encoded(vec![0; length]),
                    message_bytes: length,
                    payload: vec![],
                    offset: 0,
                })
                .collect(),
            deadline: Instant::now() + Duration::from_secs(1),
            ack: Ack::Channel(sender),
            queued_at: crate::perf::Marker::new(),
            completed: Receipts::default(),
            written: 0,
            completed_bytes: 0,
            _permit: BufferPermit::reserve(&used, 16).unwrap(),
            _flight: None,
        };
        let (mut frames, mut bytes) = (0, 0);
        for _ in 0..written {
            write.advance(1, key, &mut frames, &mut bytes);
        }
        write.fail(&TransportError::Timeout {
            operation: Operation::Send,
            transferred: written,
        });
        let failure = receiver.recv().unwrap().unwrap_err();
        let complete = [5, 12, 16]
            .into_iter()
            .filter(|end| *end <= written)
            .count();
        assert_eq!(failure.completed.len(), complete);
        assert_eq!(failure.partial, ![0, 5, 12, 16].contains(&written));
        assert_eq!(failure.error.transferred(), written);
        assert_eq!(used.load(Ordering::Acquire), 0);
    }
}
#[test]
fn shutdown_releases_queued_buffers_and_wakes_a_waiting_sender() {
    let a = identity("a@localhost", 1);
    let b = identity("b@localhost", 2);
    let (_raw, connection) = pair(&a, &b, Duration::from_secs(1));
    connection.enable_credit_stream().unwrap();
    let reactor = Reactor::new().unwrap();
    let handle = reactor.handle();
    handle.adopt(1, Arc::clone(&connection)).unwrap();
    let request = message(&b, &a);
    let sender = thread::spawn(move || connection.send_batch_owned(vec![request]));
    let until = Instant::now() + Duration::from_secs(2);
    while handle.stats().send_bytes == 0 {
        assert!(Instant::now() < until);
        thread::yield_now();
    }
    drop(reactor);
    let failure = sender.join().unwrap().unwrap_err();
    assert!(!failure.partial);
    assert!(failure.completed.is_empty());
    assert_eq!(handle.stats().send_bytes, 0);
    assert_eq!(handle.stats().active, 0);
}
#[test]
fn receive_buffer_is_reused_after_integrity_validation() {
    let a = identity("a@localhost", 1);
    let b = identity("b@localhost", 2);
    let message = message(&a, &b);
    for integrity in [Integrity::Checksum, Integrity::Mac([8; 32])] {
        let header = crate::encode_header(&message, integrity).unwrap();
        let encoded = crate::encode_with(&message, integrity).unwrap();
        assert_eq!(&header[..], &encoded[..crate::HEADER]);
        let mut frame = vec![0; ENVELOPE];
        frame.extend_from_slice(&encoded);
        let allocation = frame.as_ptr();
        let decoded = crate::decode_owned_frame(frame, ENVELOPE, integrity).unwrap();
        assert_eq!(decoded.payload.as_ptr(), allocation);
        assert_eq!(decoded, message);
        let mut corrupt = encoded;
        *corrupt.last_mut().unwrap() ^= 1;
        assert_eq!(
            crate::decode_owned_frame(corrupt, 0, integrity),
            Err(crate::Error::Integrity)
        );
    }
}

#[test]
fn read_ahead_preserves_coalesced_frames_fragments_and_frame_deadlines() {
    let a = identity("a@localhost", 1);
    let b = identity("b@localhost", 2);
    let (raw, connection) = pair(&a, &b, Duration::from_secs(1));
    connection.enable_credit_stream().unwrap();
    let mut reactor = Reactor::new().unwrap();
    reactor.handle().adopt(1, connection).unwrap();
    reactor.poll(Duration::ZERO).unwrap();
    let control = Arc::clone(&reactor.handle.control);
    let active = reactor.active.values_mut().next().unwrap();
    let mut bytes = vec![];
    for number in 1..=32 {
        let mut message = message(&a, &b);
        message.request_id = number;
        let body = crate::encode_with(&message, raw.integrity()).unwrap();
        bytes.extend_from_slice(&support::frame_header(raw.info.key, body.len()).unwrap());
        bytes.extend_from_slice(&body);
    }
    let mut out = vec![];
    consume(active, &control, &bytes[..1], &mut out).unwrap();
    let deadline = active.reading.deadline;
    consume(active, &control, &bytes[1..3], &mut out).unwrap();
    assert_eq!(active.reading.deadline, deadline);
    consume(active, &control, &bytes[3..], &mut out).unwrap();
    assert_eq!(out.len(), 32);
    assert!(active.reading.deadline.is_none());
    for (index, event) in out.iter().enumerate() {
        let Event::Message { message, .. } = event else {
            panic!("frame")
        };
        assert_eq!(message.request_id, index as u128 + 1);
    }
    drop(out);
    assert_eq!(control.receive_bytes.load(Ordering::Acquire), 0);
    assert!(matches!(
        consume(active, &control, &[0, 0, 0, 0], &mut vec![]),
        Err(TransportError::Rejected(RejectReason::FrameLength))
    ));
    assert_eq!(control.receive_bytes.load(Ordering::Acquire), 0);
}

#[test]
fn writable_work_does_not_issue_an_unready_read() {
    let a = identity("a@localhost", 1);
    let b = identity("b@localhost", 2);
    let (raw, connection) = pair(&a, &b, Duration::from_secs(1));
    connection.enable_credit_stream().unwrap();
    let mut reactor = Reactor::new().unwrap();
    let handle = reactor.handle();
    handle.adopt(1, Arc::clone(&connection)).unwrap();
    reactor.poll(Duration::ZERO).unwrap();
    let before = handle.stats().read_calls;
    let outgoing = message(&b, &a);
    let sender = thread::spawn(move || connection.send_batch_owned(vec![outgoing]).unwrap());
    let until = Instant::now() + Duration::from_secs(2);
    while !sender.is_finished() {
        assert!(Instant::now() < until);
        reactor.poll(Duration::from_millis(10)).unwrap();
    }
    sender.join().unwrap();
    assert_eq!(handle.stats().read_calls, before);
    assert_eq!(raw.receive().unwrap(), message(&b, &a));
}

#[test]
fn shards_share_one_endpoint_buffer_budget() {
    let first = Reactor::new().unwrap();
    let second = Reactor::new_shared(&first.handle()).unwrap();
    for (a, b) in [
        (
            &first.handle.control.send_bytes,
            &second.handle.control.send_bytes,
        ),
        (
            &first.handle.control.receive_bytes,
            &second.handle.control.receive_bytes,
        ),
    ] {
        assert!(Arc::ptr_eq(a, b));
        let held = BufferPermit::reserve(a, MEMORY).unwrap();
        assert!(BufferPermit::reserve(b, 1).is_err());
        drop(held);
        assert!(BufferPermit::reserve(b, 1).is_ok());
    }
}

fn native_body(raw: &mut PeerConnection) -> Vec<u8> {
    let until = Instant::now() + Duration::from_secs(2);
    let mut prefix = [0; FRAME_PREFIX];
    support::read_exact(&mut raw.control, &mut prefix, until, Operation::Receive, 0).unwrap();
    let mut body = vec![0; u32::from_le_bytes(prefix) as usize];
    support::read_exact(&mut raw.control, &mut body, until, Operation::Receive, 4).unwrap();
    support::frame_payload_profile(&body, raw.info.key, true).unwrap().to_vec()
}

#[test]
fn idle_write_completes_without_poll_and_callback_runs_after_unlock() {
    let a=identity("a@localhost",1);let b=identity("b@localhost",2);
    let (mut raw,connection)=pair(&a,&b,Duration::from_secs(1));
    connection.enable_actor_stream().unwrap();
    let reactor=Reactor::new().unwrap();let handle=reactor.handle();
    handle.adopt(1,Arc::clone(&connection)).unwrap();
    let weak=Arc::downgrade(&connection);let (tx,rx)=mpsc::sync_channel(1);
    let ack=Ack::Callback(Box::new(move|result|{
        let connection=weak.upgrade().unwrap();
        assert!(connection.send.try_lock().is_ok());
        tx.send(result).unwrap();
    }));
    let request=message(&b,&a);let expected=request.payload.clone();
    let done=connection.submit_idle_owned(vec![request],ack).ok().unwrap().unwrap();
    assert!(rx.try_recv().is_err());
    assert_eq!(native_body(&mut raw),expected);
    assert_eq!(handle.stats().polls,0);
    assert_eq!(handle.stats().send_bytes,0);
    done.complete();
    assert_eq!(rx.recv().unwrap().unwrap()[0].frame_number,1);
    assert_eq!(connection.stats().sent_frames,1);
}

#[test]
fn short_idle_write_resumes_in_reactor_without_overtaking_or_replaying() {
    for prefix in [1,5,FRAME_PREFIX+ENVELOPE+3] {
        let a=identity("a@localhost",1);let b=identity("b@localhost",2);
        let (mut raw,connection)=pair(&a,&b,Duration::from_secs(1));
        connection.enable_actor_stream().unwrap();
        let mut reactor=Reactor::new().unwrap();reactor.handle().adopt(1,Arc::clone(&connection)).unwrap();
        let relay=lock_relay(&connection).unwrap();
        let first=message(&b,&a);let expected=first.payload.clone();
        let (tx,rx)=mpsc::sync_channel(1);
        let done=relay.submit_inner(&connection,vec![first],Ack::Channel(tx),true,|slices|{
            let data=slices.iter().flat_map(|s|s.iter().copied()).take(prefix).collect::<Vec<_>>();
            (&connection.control).write_all(&data)?;Ok(data.len())
        }).ok().unwrap();
        assert!(done.is_none());assert_eq!(relay.pending.load(Ordering::Acquire),1);
        let mut second=message(&b,&a);second.payload=b"second".to_vec();
        let (tx2,rx2)=mpsc::sync_channel(1);
        assert!(relay.submit_inner(&connection,vec![second],Ack::Channel(tx2),true,|_|panic!("must not overtake the short write")).ok().unwrap().is_none());
        let until=Instant::now()+Duration::from_secs(2);
        while connection.stats().sent_frames<2 {assert!(Instant::now()<until);reactor.poll(Duration::from_millis(10)).unwrap();}
        assert_eq!(native_body(&mut raw),expected);assert_eq!(native_body(&mut raw),b"second");
        assert_eq!(rx.recv().unwrap().unwrap()[0].frame_number,1);
        assert_eq!(rx2.recv().unwrap().unwrap()[0].frame_number,2);
        assert_eq!(relay.pending.load(Ordering::Acquire),0);
        let mut third=message(&b,&a);third.payload=b"third".to_vec();
        let (tx3,rx3)=mpsc::sync_channel(1);
        connection.submit_idle_owned(vec![third],Ack::Channel(tx3)).ok().unwrap().unwrap().complete();
        assert_eq!(native_body(&mut raw),b"third");
        assert_eq!(rx3.recv().unwrap().unwrap()[0].frame_number,3);
        assert_eq!(connection.stats().sent_bytes,(3*(FRAME_PREFIX+ENVELOPE)+expected.len()+6+5) as u64);
        assert_eq!(reactor.handle().stats().send_bytes,0);
    }
}

#[test]
fn idle_queue_saturation_returns_only_unsent_work_and_fences_partial_work() {
    for prefix in [0,2] {
        let a=identity("a@localhost",1);let b=identity("b@localhost",2);
        let (_raw,connection)=pair(&a,&b,Duration::from_secs(1));
        connection.enable_actor_stream().unwrap();
        let reactor=Reactor::new().unwrap();let handle=reactor.handle();
        handle.adopt(1,Arc::clone(&connection)).unwrap();
        loop {
            let (tx,_)=mpsc::sync_channel(1);
            let command=Command::Write{peer:a.name.clone(),id:999,write:PendingWrite{
                frames:Frames::new(0),deadline:Instant::now()+Duration::from_secs(2),ack:Ack::Channel(tx),queued_at:crate::perf::Marker::new(),completed:Receipts::default(),written:0,completed_bytes:0,_permit:BufferPermit::reserve(&handle.control.send_bytes,0).unwrap(),_flight:None,
            }};
            if handle.control.sender.try_send(command).is_err(){break;}
        }
        let request=message(&b,&a);let allocation=request.payload.as_ptr();
        let (tx,rx)=mpsc::sync_channel(1);let relay=lock_relay(&connection).unwrap();
        let result=relay.submit_inner(&connection,vec![request],Ack::Channel(tx),true,|slices|{
            if prefix==0{return Err(io::ErrorKind::WouldBlock.into());}
            (&connection.control).write_all(&slices[0][..prefix])?;Ok(prefix)
        });
        assert!(rx.try_recv().is_err());
        if prefix==0 {
            let rejected=match result {Err(rejected)=>rejected,_=>panic!("unsent rejection")};
            assert_eq!(rejected.messages[0].payload.as_ptr(),allocation);
            assert!(!rejected.failure.partial);assert!(connection.is_open());
        } else {
            assert!(!connection.is_open());
            result.ok().unwrap().unwrap().complete();
            let failure=rx.recv().unwrap().unwrap_err();
            assert!(failure.partial);assert!(failure.completed.is_empty());
            assert_eq!(failure.error.transferred(),prefix);
        }
        assert_eq!(relay.pending.load(Ordering::Acquire),0);
        assert_eq!(handle.stats().send_bytes,0);
    }
}

#[test]
fn failed_idle_socket_write_is_terminal_and_never_returned_for_retry() {
    for zero in [false,true] {
        let a=identity("a@localhost",1);let b=identity("b@localhost",2);
        let (_raw,connection)=pair(&a,&b,Duration::from_secs(1));connection.enable_actor_stream().unwrap();
        let reactor=Reactor::new().unwrap();reactor.handle().adopt(1,Arc::clone(&connection)).unwrap();
        let relay=lock_relay(&connection).unwrap();let (tx,rx)=mpsc::sync_channel(1);
        let done=relay.submit_inner(&connection,vec![message(&b,&a)],Ack::Channel(tx),true,|_|{
            if zero{Ok(0)}else{Err(io::ErrorKind::ConnectionReset.into())}
        }).ok().unwrap().unwrap();
        assert!(!connection.is_open());assert!(rx.try_recv().is_err());done.complete();
        let failure=rx.recv().unwrap().unwrap_err();assert!(!failure.partial);assert!(failure.completed.is_empty());
        assert_eq!(relay.pending.load(Ordering::Acquire),0);
    }
}

#[test]
fn concurrent_idle_and_queued_writers_share_one_ordered_byte_stream() {
    let a=identity("a@localhost",1);let b=identity("b@localhost",2);
    let (mut raw,connection)=pair(&a,&b,Duration::from_secs(2));connection.enable_actor_stream().unwrap();
    let mut reactor=Reactor::new().unwrap();reactor.handle().adopt(1,Arc::clone(&connection)).unwrap();
    let reader=thread::spawn(move||{
        let mut next=[0u8;2];
        for _ in 0..128 {
            let body=native_body(&mut raw);assert_eq!(body.len(),32);
            let lane=usize::from(body[0]);assert!(lane<2);
            assert_eq!(body[1],next[lane]);assert!(body[2..].iter().all(|byte|*byte==body[1]));
            next[lane]+=1;
        }
        assert_eq!(next,[64,64]);
    });
    let writers=(0..2u8).map(|lane|{
        let connection=Arc::clone(&connection);let (a,b)=(a.clone(),b.clone());
        thread::spawn(move||{
            let mut receipts=vec![];
            for number in 0..64u8 {
                let mut request=message(&b,&a);request.payload=vec![number;32];request.payload[0]=lane;
                let receipt=if lane==0 {
                    let (tx,rx)=mpsc::sync_channel(1);
                    // A bounded queue may reject before writing; retain the
                    // exact payload/ack until it can be admitted.
                    let mut messages=vec![request];let mut ack=Ack::Channel(tx);
                    loop {
                        match connection.submit_idle_owned(messages,ack) {
                            Ok(done)=>{if let Some(done)=done{done.complete();}break;},
                            Err(rejected)=>{messages=rejected.messages;ack=rejected.ack;thread::yield_now();},
                        }
                    }
                    rx.recv_timeout(Duration::from_secs(2)).unwrap().unwrap()
                } else {connection.send_batch_owned(vec![request]).unwrap()};
                receipts.push(receipt[0].frame_number);
            }
            receipts
        })
    }).collect::<Vec<_>>();
    let until=Instant::now()+Duration::from_secs(5);
    while !writers.iter().all(|worker|worker.is_finished()) || !reader.is_finished() {
        assert!(Instant::now()<until);reactor.poll(Duration::from_millis(10)).unwrap();
    }
    reader.join().unwrap();let mut receipts=writers.into_iter().flat_map(|worker|worker.join().unwrap()).collect::<Vec<_>>();
    receipts.sort_unstable();assert_eq!(receipts,(1..=128).collect::<Vec<_>>());
    assert_eq!(connection.stats().sent_frames,128);
    assert_eq!(lock_relay(&connection).unwrap().pending.load(Ordering::Acquire),0);
    assert_eq!(reactor.handle().stats().send_bytes,0);
}

#[test]
fn dispatches_a_valid_frame_before_later_bad_input_closes_the_connection() {
    let a=identity("a@localhost",1);let b=identity("b@localhost",2);
    let (raw,connection)=pair(&a,&b,Duration::from_secs(1));connection.enable_actor_stream().unwrap();
    let mut reactor=Reactor::new().unwrap();let handle=reactor.handle();handle.adopt(1,Arc::clone(&connection)).unwrap();
    reactor.poll(Duration::ZERO).unwrap();
    let payload=b"one-complete-frame";
    let mut data=support::frame_header_profile(raw.info.key,payload.len(),true).unwrap().to_vec();
    data.extend_from_slice(payload);data.extend_from_slice(&[0;4]);
    (&raw.control).write_all(&data).unwrap();
    let mut delivered=false;let mut closed=false;let until=Instant::now()+Duration::from_secs(2);
    while !closed {
        assert!(Instant::now()<until);
        reactor.poll_dispatch(Duration::from_millis(10),|event|match event {
            Event::Actor{frame,offset,..}=>{
                assert!(!delivered);assert!(connection.is_open());
                assert_eq!(&frame[offset..],payload);delivered=true;
            },
            Event::Closed{error:TransportError::Rejected(RejectReason::FrameLength),..}=>{assert!(delivered);closed=true;},
            _=>panic!("unexpected dispatch"),
        }).unwrap();
    }
    assert_eq!(handle.stats().receive_bytes,0);
}

#[test]
fn cooperative_empty_probe_blocks_once_and_keeps_the_partial_frame_deadline(){
    let a=identity("a@localhost",1);let b=identity("b@localhost",2);
    let(raw,connection)=pair(&a,&b,Duration::from_secs(1));connection.enable_actor_stream().unwrap();
    let mut reactor=Reactor::new().unwrap();let handle=reactor.handle();handle.adopt(1,Arc::clone(&connection)).unwrap();reactor.poll(Duration::ZERO).unwrap();
    let bytes=support::frame_header_profile(raw.info.key,12,true).unwrap();
    (&raw.control).write_all(&bytes[..2]).unwrap();
    let until=Instant::now()+Duration::from_secs(2);let mut peek=[0;2];
    while !connection.control.peek(&mut peek).is_ok_and(|n|n==2){assert!(Instant::now()<until);thread::yield_now();}
    reactor.poll_dispatch_until(Duration::from_millis(20),|_|panic!("incomplete frame"),||false).unwrap();
    let deadline=reactor.active.values().next().unwrap().reading.deadline;assert!(deadline.is_some());
    let before=handle.stats();let start=Instant::now();
    reactor.poll_dispatch_until(Duration::from_millis(20),|_|panic!("no data"),||false).unwrap();
    assert!(start.elapsed()>=Duration::from_millis(10));
    assert_eq!(handle.stats().polls,before.polls+1);
    assert!(handle.stats().read_calls-before.read_calls<=2,"no blind retry loop");
    assert_eq!(reactor.active.values().next().unwrap().reading.deadline,deadline);
}
#[test]
fn goal_dispatch_defers_the_next_read_and_prefetches_retained_readiness(){
    use std::cell::Cell;
    let a=identity("a@localhost",1);let b=identity("b@localhost",2);
    let(raw,connection)=pair(&a,&b,Duration::from_secs(1));connection.enable_actor_stream().unwrap();
    let mut reactor=Reactor::new().unwrap();let handle=reactor.handle();handle.adopt(1,Arc::clone(&connection)).unwrap();reactor.poll(Duration::ZERO).unwrap();
    for round in 0..2 {
        let payload=[round+1;12];let mut bytes=support::frame_header_profile(raw.info.key,payload.len(),true).unwrap().to_vec();bytes.extend_from_slice(&payload);
        (&raw.control).write_all(&bytes).unwrap();
        let until=Instant::now()+Duration::from_secs(2);let mut peek=vec![0;bytes.len()];
        while !connection.control.peek(&mut peek).is_ok_and(|n|n==bytes.len()){assert!(Instant::now()<until);thread::yield_now();}
        let ready=Cell::new(false);let at_delivery=Cell::new(0);let before_poll=handle.stats().polls;
        while !ready.get(){
            assert!(Instant::now()<until);
            reactor.poll_dispatch_until(Duration::from_millis(10),|event|{
                let Event::Actor{frame,offset,..}=event else{panic!("actor frame")};assert_eq!(&frame[offset..],&payload);
                at_delivery.set(handle.stats().read_calls);ready.set(true);
            },||ready.get()).unwrap();
        }
        assert_eq!(handle.stats().read_calls,at_delivery.get(),"no drain read after the goal");
        assert_eq!(handle.stats().polls,before_poll,"both fresh and retained readiness run before poll");
    }
    assert_eq!(handle.stats().receive_bytes,0);
}
#[test]
fn goal_dispatch_keeps_coalesced_frames_and_partial_deadlines(){
    use std::cell::RefCell;
    let a=identity("a@localhost",1);let b=identity("b@localhost",2);
    let(raw,connection)=pair(&a,&b,Duration::from_secs(1));connection.enable_actor_stream().unwrap();
    let mut reactor=Reactor::new().unwrap();reactor.handle().adopt(1,connection).unwrap();reactor.poll(Duration::ZERO).unwrap();
    let control=Arc::clone(&reactor.handle.control);let active=reactor.active.values_mut().next().unwrap();
    let frame=|value|{let mut bytes=support::frame_header_profile(raw.info.key,1,true).unwrap().to_vec();bytes.push(value);bytes};
    let mut bytes=frame(1);bytes.extend(frame(2));let third=frame(3);bytes.extend_from_slice(&third[..2]);
    let delivered=RefCell::new(Vec::new());
    let mut sink=Until{deliver:|event|{let Event::Actor{frame,offset,..}=event else{panic!("frame")};delivered.borrow_mut().push(frame[offset]);},ready:||!delivered.borrow().is_empty(),emitted:false};
    consume(active,&control,&bytes,&mut sink).unwrap();assert_eq!(*delivered.borrow(),vec![1,2]);assert_eq!(active.reading.prefix_at,2);
    let deadline=active.reading.deadline;consume(active,&control,&third[2..3],&mut sink).unwrap();assert_eq!(active.reading.deadline,deadline);
    consume(active,&control,&third[3..],&mut sink).unwrap();assert_eq!(*delivered.borrow(),vec![1,2,3]);assert!(active.reading.deadline.is_none());
    let mut invalid=frame(4);invalid.extend_from_slice(&[0;4]);
    assert!(matches!(consume(active,&control,&invalid,&mut sink),Err(TransportError::Rejected(RejectReason::FrameLength))));
    assert_eq!(*delivered.borrow(),vec![1,2,3,4]);assert_eq!(control.receive_bytes.load(Ordering::Acquire),0);
}
#[test]
fn inline_envelope_preserves_wire_layout_and_checked_length() {
    let key=SessionKey{local_nonce:0x1122,peer_nonce:0x3344,local_incarnation:0x5566,peer_incarnation:0x7788};
    for actor in [false,true] {
        let bytes=support::frame_header_profile(key,123,actor).unwrap();
        let mut expected=Vec::new();expected.extend_from_slice(&(ENVELOPE as u32+123).to_le_bytes());
        expected.extend_from_slice(FRAME_MAGIC);expected.extend_from_slice(&VERSION.to_le_bytes());expected.extend_from_slice(&u16::from(actor).to_le_bytes());
        for n in [key.local_nonce,key.peer_nonce,key.local_incarnation,key.peer_incarnation]{expected.extend_from_slice(&n.to_le_bytes());}
        assert_eq!(bytes.as_slice(),expected);
    }
    assert!(matches!(support::frame_header_profile(key,usize::MAX,true),Err(TransportError::Rejected(RejectReason::FrameLength))));
    assert!(matches!(support::frame_header_profile(key,u32::MAX as usize,true),Err(TransportError::Rejected(RejectReason::FrameLength))));
}

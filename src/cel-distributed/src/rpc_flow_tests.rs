//! Isolated ephemeral loopback checks, without discovery daemons or VMs.
use super::*;
use std::net::{TcpListener,TcpStream};
use crate::{NodeId,cookie::Cookie,transport::{PeerConnection,PeerOptions,TransportPolicy}};
#[test]
fn frozen_deploy_observer_does_not_retain_shutdown_endpoint_resources(){
 let(left,mut right)=endpoints(2);let observer=left.handle().observer();let before=observer.snapshot();assert!(!before.closed);assert_eq!(before.peers.len(),1);
 drop(left);until(||observer.shared.upgrade().is_none());let after=observer.snapshot();assert!(after.closed);assert!(after.peers.is_empty());assert!(after.exports.is_empty());assert!(after.reactor.is_none());right.shutdown();
}
fn identities()->(NodeIdentity,NodeIdentity){
 (NodeIdentity::new(NodeName::parse("a@localhost").unwrap(),NodeId([1;16]),11).unwrap(),
  NodeIdentity::new(NodeName::parse("b@localhost").unwrap(),NodeId([2;16]),22).unwrap())
}
fn leases(a:&NodeIdentity,b:&NodeIdentity,first:u64)->(PeerLease,PeerLease){
 let listener=TcpListener::bind("127.0.0.1:0").unwrap();let address=listener.local_addr().unwrap();
 let mut options=PeerOptions{policy:TransportPolicy::Cookie,cookie:Some(Cookie::new(b"credit-test-cookie").unwrap()),..Default::default()};
 // RPC rolling credit must supersede these lifetime quotas, not weaken
 // the negotiated per-message size or any standalone transport quota.
 options.limits.max_session_frames=2;options.limits.max_session_bytes=2*1024*1024;
 let (local,peer,accept_options)=(b.clone(),a.clone(),options.clone());
 let accepted=thread::spawn(move||{let(stream,_)=listener.accept().unwrap();PeerConnection::accept(stream,local,peer,accept_options).unwrap()});
 let stream=TcpStream::connect_timeout(&address,Duration::from_secs(2)).unwrap();
 let connected=PeerConnection::connect(stream,a.clone(),b.clone(),options).unwrap();
 (PeerLease::testing(connected,first),PeerLease::testing(accepted.join().unwrap(),first+1))
}
fn endpoints(frames:u64)->(Endpoint,Endpoint){
 let(a,b)=identities();let(la,lb)=leases(&a,&b,1);let credit=CreditConfig{frames,bytes:1024*1024};
 let exports=vec![ExportSpec{name:"counter".into(),actor_type:42,version:1,directory:[7;32],handlers:BTreeSet::from([1])}];
 (Endpoint::start_flow(a,vec![la],vec![],LivenessConfig::default(),credit.clone(),BatchConfig::default()).unwrap(),
  Endpoint::start_flow(b,vec![lb],exports,LivenessConfig::default(),credit,BatchConfig::default()).unwrap())
}
fn until(mut condition:impl FnMut()->bool){
 let at=Instant::now()+Duration::from_secs(3);
 while !condition(){assert!(Instant::now()<at,"bounded RPC progress timed out");thread::sleep(Duration::from_millis(2));}
}
fn completion(pending:&mut Pending)->Completion{
 let mut answer=None;until(||{answer=pending.poll().unwrap();answer.is_some()});answer.unwrap()
}
fn binding(handle:&Handle,peer:&NodeName)->Binding{
 let mut pending=handle.lookup(peer,"counter",42,1,[7;32],Duration::from_secs(3)).unwrap();
 match completion(&mut pending).into_result().unwrap(){Answer::Found(binding)=>binding,_=>panic!("lookup")}
}
fn request(handle:&Handle,binding:&Binding,reference:Reference)->Pending{
 handle.request(binding,reference,1,vec![9;30],Duration::from_secs(3)).unwrap()
}
fn receive(endpoint:&Endpoint)->Incoming{endpoint.receive_timeout(Duration::from_secs(2)).unwrap().expect("incoming request")}
fn reply(incoming:Incoming)->WriteReceipt{
 match incoming.reply(vec![3;20]){Ok(receipt)=>receipt,Err((error,_,_))=>panic!("reply admission: {error}")}
}
fn assert_reply(pending:&mut Pending){assert!(matches!(completion(pending).into_result(),Ok(Answer::Reply(bytes)) if bytes==vec![3;20]));}
#[test]
fn coordinated_release_control_acl_and_response_identity(){
 use crate::release::{Command,Reply,Action,Phase};
 let(a,b)=endpoints(2);let(ah,bh)=(a.handle(),b.handle());
 let command=Command{transaction:Reference::fresh().unwrap(),release:[3;32],action:Action::Prepare,drain_ms:500};
 let mut pending=ah.release_command(&bh.local().name,"deploy",command.clone(),Duration::from_secs(1)).unwrap();
 assert!(matches!(completion(&mut pending).into_result().unwrap(),Answer::Rejected(_)));
 bh.allow_release_coordinator(ah.local().name.clone(),true).unwrap();
 let mut pending=ah.release_command(&bh.local().name,"deploy",command.clone(),Duration::from_secs(1)).unwrap();let incoming=receive(&b);
 assert!(incoming.release_authorized());
 bh.allow_release_coordinator(ah.local().name.clone(),false).unwrap();assert!(!incoming.release_authorized());
 bh.allow_release_coordinator(ah.local().name.clone(),true).unwrap();
 let mut reply=Reply{transaction:Reference::fresh().unwrap(),release:command.release,phase:Phase::Prepared,actors:2,detail:String::new()};
 let incoming=match incoming.release_reply(reply.clone()){Err((Error::Protocol,incoming))=>incoming,_=>panic!("mismatched transaction accepted")};
 reply.transaction=command.transaction;
 incoming.release_reply(reply.clone()).map_err(|(error,_)|error).unwrap().wait(Duration::from_secs(1)).unwrap();
 assert!(matches!(completion(&mut pending).into_result().unwrap(),Answer::Release(actual) if actual==reply));
 assert!(ah.peer_info(&bh.local().name).unwrap().connected);
}
#[test]
fn coordinated_release_retries_lost_commit_ack_before_release(){
 use crate::release::{Coordinator,CoordinatorPhase,Reply,Action,Phase};
 let(a,b)=endpoints(2);let(ah,bh)=(a.handle(),b.handle());bh.allow_release_coordinator(ah.local().name.clone(),true).unwrap();
 let mut coordinator=Coordinator::new(ah,vec![(bh.local().name.clone(),"deploy".into())],[3;32],Duration::from_secs(1),Duration::from_millis(20)).unwrap();
 let transaction=coordinator.transaction();let mut commits=0;let mut retries=0;let mut committed=false;
 until(||{
  let phase=coordinator.poll();
  while let Some(incoming)=b.try_receive().unwrap(){
   let IncomingKind::Release{command,..}=&incoming.operation else{panic!("control expected")};assert_eq!(command.transaction,transaction);
   let phase=match command.action{
    Action::Drain=>Phase::Drained,
    Action::Prepare=>Phase::Prepared,
    Action::Status=>if committed{Phase::Committed}else{Phase::Prepared},
    Action::Commit=>{retries+=1;if !committed{commits+=1;committed=true;drop(incoming);continue;}Phase::Committed},
    Action::Release=>{assert!(committed&&retries>=2);Phase::Released},
    Action::Abort=>panic!("commit decision aborted"),
   };
   let reply=Reply{transaction,release:command.release,phase,actors:2,detail:String::new()};
   incoming.release_reply(reply).map_err(|(error,_)|error).unwrap().wait(Duration::from_secs(1)).unwrap();
  }
  phase==CoordinatorPhase::Released
 });
 assert_eq!(commits,1);assert!(coordinator.abort().is_err());assert!(a.handle().peer_info(&bh.local().name).unwrap().connected);
}
#[test]
fn coordinated_release_incarnation_change_cannot_use_stale_commit_ack(){
 use crate::release::{Coordinator,CoordinatorPhase,Reply,Action,Phase};
 let(a,b)=endpoints(2);let(ah,bh)=(a.handle(),b.handle());bh.allow_release_coordinator(ah.local().name.clone(),true).unwrap();
 let mut coordinator=Coordinator::new(ah.clone(),vec![(bh.local().name.clone(),"deploy".into())],[3;32],Duration::from_secs(2),Duration::from_secs(1)).unwrap();
 coordinator.poll();let incoming=receive(&b);let IncomingKind::Release{command,..}=&incoming.operation else{panic!("drain expected")};
 assert_eq!(command.action,Action::Drain);
 let reply=Reply{transaction:command.transaction,release:command.release,phase:Phase::Drained,actors:1,detail:String::new()};
 incoming.release_reply(reply).map_err(|(error,_)|error).unwrap().wait(Duration::from_secs(1)).unwrap();
 until(||coordinator.poll()==CoordinatorPhase::Preparing);
 let incoming=receive(&b);let IncomingKind::Release{command,..}=&incoming.operation else{panic!("prepare expected")};assert_eq!(command.action,Action::Prepare);
 let reply=Reply{transaction:command.transaction,release:command.release,phase:Phase::Prepared,actors:1,detail:String::new()};
 incoming.release_reply(reply).map_err(|(error,_)|error).unwrap().wait(Duration::from_secs(1)).unwrap();
 until(||coordinator.poll()==CoordinatorPhase::Committing);
 let incoming=receive(&b);let IncomingKind::Release{command,..}=&incoming.operation else{panic!("commit expected")};assert_eq!(command.action,Action::Commit);
 let reply=Reply{transaction:command.transaction,release:command.release,phase:Phase::Committed,actors:1,detail:String::new()};
 incoming.release_reply(reply).map_err(|(error,_)|error).unwrap().wait(Duration::from_secs(1)).unwrap();
 assert!(a.receive_timeout(Duration::from_millis(20)).unwrap().is_none());
 health::close_peer(&ah.shared,&bh.local().name,1,DownReason::TransportLost);
 until(||ah.peer_info(&bh.local().name).unwrap().replace_ready);bh.close();
 let mut replacement=bh.local().clone();replacement.incarnation+=1;
 let(la,lb)=leases(ah.local(),&replacement,3);ah.replace_lease(la).unwrap();
 let replacement=Endpoint::start(replacement,vec![lb]).unwrap();
 assert_eq!(coordinator.poll(),CoordinatorPhase::InDoubt);assert!(coordinator.commit_decided());assert!(coordinator.abort().is_err());
 assert_eq!(coordinator.poll(),CoordinatorPhase::InDoubt);assert!(replacement.receive_timeout(Duration::from_millis(20)).unwrap().is_none());
}
#[test]
fn signed_publication_directory_failure_preserves_binding_and_owner(){
 let(_a,b)=endpoints(2);let node=b.handle();let old=node.exported_bindings().pop().unwrap();let address=old.address;
 node.bind_export_context(address,9).unwrap();
 let failed=node.update_export_with(&old,9,2,[2;32],BTreeSet::from([1]),||Err::<(),_>("abort"));
 assert!(matches!(failed,Err(ExportUpdateError::Apply("abort"))));assert_eq!(node.exported_bindings(),vec![old.clone()]);
 let wrong=node.update_export_with(&old,10,2,[2;32],BTreeSet::from([1]),||Ok::<_,()>(()));
 assert!(matches!(wrong,Err(ExportUpdateError::Directory(_))));
 let(next,())=node.update_export_with(&old,9,2,[2;32],BTreeSet::from([1]),||Ok::<_,()>(())).unwrap();
 assert_eq!(next.address,address);assert_eq!(next.version,2);
 assert!(matches!(node.update_export_with(&old,9,3,[3;32],BTreeSet::from([1]),||Ok::<_,()>(())),Err(ExportUpdateError::Directory(Error::StaleBinding))));
 let second=node.publish("second",42,1,[7;32],BTreeSet::from([1])).unwrap();node.bind_export_context(second,10).unwrap();
 let update=ExportUpdate{expected:next.clone(),owner:9,version:3,directory:[3;32],handlers:BTreeSet::from([1])};
 let omitted=node.update_exports_for_owners_with(&BTreeSet::from([9,10]),vec![update],||->Result<(),()>{panic!("omitted owner must not commit")});
 assert!(matches!(omitted,Err(ExportUpdateError::Directory(Error::Schema))));assert!(node.exported_bindings().contains(&next));
}
#[test]
fn failed_reusing_admission_restores_body_and_allows_retry(){
 let(a,b)=endpoints(2);let(ah,bh)=(a.handle(),b.handle());let target=binding(&ah,&bh.local().name);
 let mut pending=request(&ah,&target,Reference::fresh().unwrap());let mut incoming=receive(&b);
 let mut packet=incoming.packet.header();packet.kind=Kind::Reply;packet.ttl=0;packet.body=std::mem::take(&mut incoming.payload);
 let allocation=packet.body.as_ptr();let bytes=bh.shared.write_bytes.load(Ordering::Acquire);
 let missing=NodeName::parse("missing@localhost").unwrap();
 assert!(matches!(enqueue_reusing(&bh.shared,&missing,incoming.connection_id,&mut packet,None,incoming._credit.clone()),Err(Error::PeerMissing)));
 assert_eq!(packet.body,vec![9;30]);assert_eq!(packet.body.as_ptr(),allocation);assert_eq!(bh.shared.write_bytes.load(Ordering::Acquire),bytes);
 match incoming.reply(packet.body){Ok(receipt)=>receipt.wait(Duration::from_secs(1)).unwrap(),Err((error,_,_))=>panic!("retry: {error}")}
 assert!(matches!(completion(&mut pending).into_result(),Ok(Answer::Reply(bytes)) if bytes==vec![9;30]));
}
#[test]
fn duplicate_reference_preserves_original_waiter_and_admission_budget(){
 let(a,b)=endpoints(2);let(ah,bh)=(a.handle(),b.handle());let target=binding(&ah,&bh.local().name);
 let reference=Reference::fresh().unwrap();let mut pending=request(&ah,&target,reference);let incoming=receive(&b);
 let budget=ah.shared.request_bytes.load(Ordering::Acquire);
 assert!(matches!(ah.request(&target,reference,1,vec![1],Duration::from_secs(1)),Err(Error::Full)));
 assert_eq!(ah.shared.request_bytes.load(Ordering::Acquire),budget);
 assert_eq!(ah.shared.peers[&target.peer].active.load(Ordering::Acquire),1);
 reply(incoming).wait(Duration::from_secs(1)).unwrap();assert_reply(&mut pending);
 assert_eq!(ah.shared.request_bytes.load(Ordering::Acquire),0);
 assert_eq!(ah.shared.peers[&target.peer].active.load(Ordering::Acquire),0);
}
#[test]
fn blocking_wait_falls_back_while_an_endpoint_receiver_owns_io(){
 let(a,b)=endpoints(2);let(ah,bh)=(a.handle(),b.handle());let target=binding(&ah,&bh.local().name);
 let worker=thread::spawn(move||{assert!(matches!(a.receive_timeout(Duration::from_secs(2)),Err(Error::Closed)));});
 until(||ah.shared.drivers[0].active());
 let pending=request(&ah,&target,Reference::fresh().unwrap());
 let waiter=thread::spawn(move||pending.wait(Duration::from_secs(1)).unwrap().into_result().unwrap());
 reply(receive(&b)).wait(Duration::from_secs(1)).unwrap();
 assert!(matches!(waiter.join().unwrap(),Answer::Reply(_)));ah.close();worker.join().unwrap();
}
#[test]
fn blocking_to_pipeline_transition_releases_idle_receive_ownership(){
 let(a,b)=endpoints(2);let(ah,bh)=(a.handle(),b.handle());let target=binding(&ah,&bh.local().name);
 let pending=request(&ah,&target,Reference::fresh().unwrap());reply(receive(&b)).wait(Duration::from_secs(1)).unwrap();
 pending.wait(Duration::from_secs(1)).unwrap().into_result().unwrap();
 let first=request(&ah,&target,Reference::fresh().unwrap());let second=request(&ah,&target,Reference::fresh().unwrap());
 let waiter=thread::spawn(move||first.wait(Duration::from_secs(1)).unwrap().into_result().unwrap());
 reply(receive(&b)).wait(Duration::from_secs(1)).unwrap();assert!(matches!(waiter.join().unwrap(),Answer::Reply(_)));
 reply(receive(&b)).wait(Duration::from_secs(1)).unwrap();second.wait(Duration::from_secs(1)).unwrap().into_result().unwrap();
}
#[test]
fn blocking_wait_drives_serial_reply_without_the_async_callback(){
 let(a,b)=endpoints(2);let(ah,bh)=(a.handle(),b.handle());let target=binding(&ah,&bh.local().name);
 let wakes=Arc::new(AtomicUsize::new(0));let count=Arc::clone(&wakes);
 let client=ah.with_completion_waker(Arc::new(move||{count.fetch_add(1,Ordering::Relaxed);}));
 let pending=request(&client,&target,Reference::fresh().unwrap());let cell=Arc::clone(&pending.alive);
 let worker=thread::spawn(move||pending.wait(Duration::from_secs(2)).unwrap().into_result().unwrap());
 until(||cell.blocking());reply(receive(&b)).wait(Duration::from_secs(1)).unwrap();
 assert!(matches!(worker.join().unwrap(),Answer::Reply(bytes) if bytes==vec![3;20]));
 assert_eq!(wakes.load(Ordering::Acquire),0);assert!(lock(&ah.shared.waiting).is_empty());
 assert_eq!(ah.shared.request_bytes.load(Ordering::Acquire),0);
}
#[test]
fn concurrent_blocking_waits_match_out_of_order_replies(){
 let(a,b)=endpoints(2);let(ah,bh)=(a.handle(),b.handle());let target=binding(&ah,&bh.local().name);
 let first=request(&ah,&target,Reference::fresh().unwrap());let second=request(&ah,&target,Reference::fresh().unwrap());
 let first_cell=Arc::clone(&first.alive);let second_cell=Arc::clone(&second.alive);
 let first_waiter=thread::spawn(move||first.wait(Duration::from_secs(2)).unwrap().into_result().unwrap());
 let second_waiter=thread::spawn(move||second.wait(Duration::from_secs(2)).unwrap().into_result().unwrap());
 until(||first_cell.blocking()&&second_cell.blocking());
 let first_incoming=receive(&b);let second_incoming=receive(&b);
 second_incoming.reply(vec![2]).map_err(|(error,_,_)|error).unwrap().wait(Duration::from_secs(1)).unwrap();
 first_incoming.reply(vec![1]).map_err(|(error,_,_)|error).unwrap().wait(Duration::from_secs(1)).unwrap();
 assert!(matches!(first_waiter.join().unwrap(),Answer::Reply(bytes) if bytes==[1]));
 assert!(matches!(second_waiter.join().unwrap(),Answer::Reply(bytes) if bytes==[2]));
 assert!(lock(&ah.shared.waiting).is_empty());
}

#[test]
fn blocking_wait_uses_the_requests_shard_with_multiple_peers(){
 let(a,_)=identities();let mut local_leases=Vec::new();let mut remote_endpoints=Vec::new();
 for index in 0..3{
  let peer=NodeIdentity::new(NodeName::parse(&format!("target{index}@localhost")).unwrap(),NodeId([index+2;16]),u64::from(index)+30).unwrap();
  let(local,remote)=leases(&a,&peer,u64::from(index)*2+1);
  local_leases.push(local);
  let exports=vec![ExportSpec{name:"counter".into(),actor_type:42,version:1,directory:[7;32],handlers:BTreeSet::from([1])}];
  remote_endpoints.push(Endpoint::start_exported(peer,vec![remote],exports).unwrap());
 }
 let local=Endpoint::start(a,local_leases).unwrap();let handle=local.handle();
 let mut waiters=Vec::new();let mut cells=Vec::new();
 for(index,remote)in remote_endpoints.iter().enumerate(){
  let target=binding(&handle,&remote.handle().local().name);
  let mut request_body=Vec::with_capacity(256);
  request_body.push(index as u8);
  let pending=handle.request(&target,Reference::fresh().unwrap(),1,request_body,Duration::from_secs(3)).unwrap();
  assert_eq!(pending.reactor,index%handle.reactor_count());
  cells.push(Arc::clone(&pending.alive));
  waiters.push(thread::spawn(move||pending.wait(Duration::from_secs(2)).unwrap().into_result().unwrap()));
 }
 until(||cells.iter().all(|cell|cell.blocking()));
 for(index,remote)in remote_endpoints.iter().enumerate().rev(){
  let incoming=receive(remote);assert_eq!(incoming.payload,[index as u8]);
  incoming.reply(vec![index as u8+1]).map_err(|(error,_,_)|error).unwrap().wait(Duration::from_secs(1)).unwrap();
 }
 for(index,waiter)in waiters.into_iter().enumerate(){
  assert!(matches!(waiter.join().unwrap(),Answer::Reply(bytes) if bytes==[index as u8+1]));
 }
}
#[test]
fn blocking_timeout_cancels_local_pending_and_late_reply_releases_credit(){
 let(a,b)=endpoints(2);let(ah,bh)=(a.handle(),b.handle());let target=binding(&ah,&bh.local().name);
 let pending=request(&ah,&target,Reference::fresh().unwrap());let held=receive(&b);
 assert!(matches!(pending.wait(Duration::from_millis(5)),Err(Error::Timeout)));
 assert!(lock(&ah.shared.waiting).is_empty());assert_eq!(ah.shared.request_bytes.load(Ordering::Acquire),0);
 reply(held).wait(Duration::from_secs(1)).unwrap();
 until(||bh.peer_info(&ah.local().name).unwrap().reply_credit_frames==2);
 let pending=request(&ah,&target,Reference::fresh().unwrap());reply(receive(&b)).wait(Duration::from_secs(1)).unwrap();
 assert!(matches!(pending.wait(Duration::from_secs(2)).unwrap().into_result(),Ok(Answer::Reply(_))));
}
#[test]
fn endpoint_close_releases_a_blocking_waiter(){
 let(a,b)=endpoints(2);let(ah,bh)=(a.handle(),b.handle());let target=binding(&ah,&bh.local().name);
 let pending=request(&ah,&target,Reference::fresh().unwrap());let cell=Arc::clone(&pending.alive);
 let worker=thread::spawn(move||pending.wait(Duration::from_secs(2)).map(Completion::into_result));
 until(||cell.blocking());ah.close();
 assert!(matches!(worker.join().unwrap(),Err(Error::Closed|Error::DeliveryUnknown)|Ok(Err(Error::DeliveryUnknown))));
}
#[test]
fn queued_publication_before_acquiring_the_driver_never_enters_a_long_poll(){
 let(a,b)=endpoints(4);let(ah,bh)=(a.handle(),b.handle());let target=binding(&ah,&bh.local().name);
 let mut pending=request(&ah,&target,Reference::fresh().unwrap());
 until(||bh.shared.incoming[0].pending());
 // Simulate publication after the consumer's first empty check but before
 // it obtains the reactor lock. The queued item must prevent a blocking poll.
 let began=Instant::now();bh.shared.drivers[0].receive(&bh.shared,Duration::from_secs(1)).unwrap();
 assert!(began.elapsed()<Duration::from_millis(75));
 reply(receive(&b)).wait(Duration::from_secs(1)).unwrap();assert_reply(&mut pending);
}
#[test]
fn background_resumes_admission_while_the_business_thread_is_busy(){
 let(a,b)=endpoints(4);let(ah,bh)=(a.handle(),b.handle());let target=binding(&ah,&bh.local().name);
 let mut first=request(&ah,&target,Reference::fresh().unwrap());let held=receive(&b);
 // The consumer has driven I/O once. It now keeps the first call without
 // making any receive/try_receive calls while more network work arrives.
 let mut second=request(&ah,&target,Reference::fresh().unwrap());
 until(||bh.peer_info(&ah.local().name).unwrap().receive_inflight_frames==2);
 reply(held).wait(Duration::from_secs(1)).unwrap();assert_reply(&mut first);
 reply(receive(&b)).wait(Duration::from_secs(1)).unwrap();assert_reply(&mut second);
}
#[test]
fn repeated_consumer_background_transfers_keep_fifo_and_exact_credit(){
 let(a,b)=endpoints(2);let(ah,bh)=(a.handle(),b.handle());let target=binding(&ah,&bh.local().name);
 for index in 0..20 {
  let mut pending=request(&ah,&target,Reference::fresh().unwrap());
  let incoming=receive(&b);assert_eq!(incoming.payload,vec![9;30]);
  reply(incoming).wait(Duration::from_secs(1)).unwrap();assert_reply(&mut pending);
  if index%2==0 {thread::sleep(Duration::from_millis(3));}
 }
 until(||bh.peer_info(&ah.local().name).unwrap().receive_inflight_frames==0);
 assert_eq!(ah.shared.request_bytes.load(Ordering::Acquire),0);
}
#[test]
fn shutdown_retires_shared_reactor_writes_before_joining_producers(){
 let(a,b)=endpoints(4);let(ah,bh)=(a.handle(),b.handle());let target=binding(&ah,&bh.local().name);
 let mut requests=vec![];
 for _ in 0..4 {requests.push(request(&ah,&target,Reference::fresh().unwrap()));}
 let incoming=receive(&b);let began=Instant::now();drop(b);drop(incoming);
 assert!(began.elapsed()<Duration::from_secs(2));
 for pending in &mut requests {until(||matches!(pending.poll(),Ok(Some(_))|Err(_)));}
 assert_eq!(bh.reactor_stats().active,0);
}
#[test]
fn rejected_binding_releases_request_slots_and_does_not_cross_incarnations(){
 let(a,b)=endpoints(1);let(ah,bh)=(a.handle(),b.handle());let target=binding(&ah,&bh.local().name);
 let mut stale=target.clone();stale.address.owner_epoch+=1;
 assert!(matches!(ah.request(&stale,Reference::fresh().unwrap(),1,vec![],Duration::from_secs(1)),Err(Error::StaleBinding)));
 assert!(matches!(ah.stop_remote(&stale,Duration::from_secs(1)),Err(Error::StaleBinding)));
 assert!(lock(&ah.shared.waiting).is_empty());assert_eq!(ah.shared.request_bytes.load(Ordering::Acquire),0);
 let peer=&ah.shared.peers[&target.peer];assert_eq!(peer.active.load(Ordering::Acquire),0);assert_eq!(peer.writes.load(Ordering::Acquire),0);
 let mut pending=request(&ah,&target,Reference::fresh().unwrap());reply(receive(&b)).wait(Duration::from_secs(1)).unwrap();assert_reply(&mut pending);
}
#[test]
fn cancellation_after_response_claim_does_not_wake_an_abandoned_caller(){
 let(a,b)=endpoints(1);let bh=b.handle();let target=binding(&a.handle(),&bh.local().name);
 let wakes=Arc::new(AtomicUsize::new(0));let signal=Arc::clone(&wakes);
 let ah=a.handle().with_completion_waker(Arc::new(move||{signal.fetch_add(1,Ordering::Relaxed);}));
 let reference=Reference::fresh().unwrap();let pending=request(&ah,&target,reference);let held=receive(&b);
 let claimed=lock(&ah.shared.waiting).remove(&reference).unwrap();drop(pending);
 finish(claimed,Ok(Answer::Reply(vec![5])),None);drop(held);
 assert_eq!(wakes.load(Ordering::Acquire),0);assert_eq!(ah.shared.request_bytes.load(Ordering::Acquire),0);
 assert_eq!(ah.shared.peers[&target.peer].active.load(Ordering::Acquire),0);
}
#[test]
fn closing_endpoint_wakes_a_blocked_business_receiver(){
 let(_a,b)=endpoints(1);let handle=b.handle();let began=Instant::now();
 let worker=thread::spawn(move||{assert!(matches!(b.receive_timeout(Duration::from_secs(30)),Err(Error::Closed)));});
 handle.close();worker.join().unwrap();assert!(began.elapsed()<Duration::from_secs(2));
}
#[test]
fn custody_blocks_and_resumes_both_directions_without_lifetime_exhaustion(){
 let(a,b)=endpoints(1);let(ah,bh)=(a.handle(),b.handle());let binding=binding(&ah,&bh.local().name);
 let mut first=request(&ah,&binding,Reference::fresh().unwrap());let held=receive(&b);
 let mut second=request(&ah,&binding,Reference::fresh().unwrap());
 assert!(b.receive_timeout(Duration::from_millis(40)).unwrap().is_none());
 assert_eq!(bh.peer_info(&ah.local().name).unwrap().receive_inflight_frames,1);
 reply(held).wait(Duration::from_secs(1)).unwrap();
 let held_completion=completion(&mut first);let next=receive(&b);let second_receipt=reply(next);
 until(||bh.peer_info(&ah.local().name).unwrap().reply_credit_frames==0);
 assert!(second.poll().unwrap().is_none());
 assert!(matches!(held_completion.into_result(),Ok(Answer::Reply(_))));
 second_receipt.wait(Duration::from_secs(1)).unwrap();assert_reply(&mut second);
 for _ in 0..5{
  let mut pending=request(&ah,&binding,Reference::fresh().unwrap());
  reply(receive(&b)).wait(Duration::from_secs(1)).unwrap();assert_reply(&mut pending);
 }
 assert!(ah.peer_info(&bh.local().name).unwrap().connected);
 assert!(bh.peer_info(&ah.local().name).unwrap().connected);
}
#[test]
fn replacement_fences_old_requests_custody_bindings_and_pending_drop(){
 let(a,b)=endpoints(2);let(ah,bh)=(a.handle(),b.handle());let old=binding(&ah,&bh.local().name);
 let reference=Reference::fresh().unwrap();let mut previous=request(&ah,&old,reference);let old_incoming=receive(&b);
 let mut previous_two=request(&ah,&old,Reference::fresh().unwrap());let old_custody=receive(&b);
 health::close_peer(&ah.shared,&bh.local().name,1,DownReason::TransportLost);
 until(||ah.peer_info(&bh.local().name).unwrap().replace_ready&&bh.peer_info(&ah.local().name).unwrap().replace_ready);
 assert_eq!(completion(&mut previous).into_result().unwrap_err(),Error::DeliveryUnknown);
 assert_eq!(completion(&mut previous_two).into_result().unwrap_err(),Error::DeliveryUnknown);
 let(la,lb)=leases(ah.local(),bh.local(),3);ah.replace_lease(la).unwrap();bh.replace_lease(lb).unwrap();
 assert!(!ah.binding_live(&old));
 assert!(matches!(ah.request(&old,Reference::fresh().unwrap(),1,vec![],Duration::from_secs(1)),Err(Error::StaleBinding)));
 let fresh=binding(&ah,&bh.local().name);
 until(||bh.peer_info(&ah.local().name).unwrap().receive_inflight_frames==0);
 match old_incoming.reply(vec![]){Err((Error::StaleBinding|Error::Closed,_,_))=>{},_=>panic!("old reply crossed sessions")}
 drop(old_custody);
 assert_eq!(bh.peer_info(&ah.local().name).unwrap().receive_inflight_frames,0);
 // Reuse the full Ref intentionally: the old Pending's Drop must not
 // erase a new waiting entry with that same Ref in a different session.
 let mut current=request(&ah,&fresh,reference);drop(previous);
 reply(receive(&b)).wait(Duration::from_secs(1)).unwrap();assert_reply(&mut current);
 assert!(b.receive_timeout(Duration::from_millis(40)).unwrap().is_none());
 let events=ah.take_events();assert_eq!(events.dropped,0);assert_eq!(events.events.len(),3);
 assert!(matches!(events.events.as_slice(),[NodeEvent::NodeUp{connection_id:1,..},NodeEvent::NodeDown{connection_id:1,..},NodeEvent::NodeUp{connection_id:3,..}]));
 assert_eq!(ah.peer_info(&bh.local().name).unwrap().reconnects,1);
}
#[test]
fn late_ingress_publication_after_replacement_is_discarded_on_dequeue(){
 let(a,b)=endpoints(2);let(ah,bh)=(a.handle(),b.handle());let old=binding(&ah,&bh.local().name);
 let mut pending=request(&ah,&old,Reference::fresh().unwrap());let held=receive(&b);
 health::close_peer(&ah.shared,&bh.local().name,old.connection_id,DownReason::TransportLost);
 until(||ah.peer_info(&bh.local().name).unwrap().replace_ready&&bh.peer_info(&ah.local().name).unwrap().replace_ready);
 assert_eq!(completion(&mut pending).into_result().unwrap_err(),Error::DeliveryUnknown);
 let(la,lb)=leases(ah.local(),bh.local(),3);ah.replace_lease(la).unwrap();bh.replace_lease(lb).unwrap();
 let fresh=binding(&ah,&bh.local().name);
 until(||bh.peer_info(&ah.local().name).unwrap().receive_inflight_frames==0);
 // Recreate the validation/publication race deterministically: the item was
 // admitted by the old lease but reaches the mailbox after its replacement.
 assert!(bh.shared.incoming[0].try_send(held).is_ok());
 assert!(b.try_receive().unwrap().is_none());
 assert_eq!(bh.peer_info(&ah.local().name).unwrap().receive_inflight_frames,0);
 let mut live=request(&ah,&fresh,Reference::fresh().unwrap());reply(receive(&b)).wait(Duration::from_secs(1)).unwrap();assert_reply(&mut live);
}
#[test]
fn multi_peer_batch_preserves_fifo_and_holds_credit_until_reply(){
 let(a,b)=identities();let c=NodeIdentity::new(NodeName::parse("c@localhost").unwrap(),NodeId([3;16]),33).unwrap();
 let(la,lb)=leases(&a,&b,1);let(lc,lb2)=leases(&c,&b,3);
 let credit=CreditConfig{frames:4,bytes:1024*1024};
 let exports=vec![ExportSpec{name:"counter".into(),actor_type:42,version:1,directory:[7;32],handlers:BTreeSet::from([1])}];
 let a=Endpoint::start_flow(a,vec![la],vec![],LivenessConfig::default(),credit.clone(),BatchConfig::default()).unwrap();
 let _c=Endpoint::start(c,vec![lc]).unwrap();
 let b=Endpoint::start_flow(b,vec![lb,lb2],exports,LivenessConfig::default(),credit,BatchConfig::default()).unwrap();
 let(ah,bh)=(a.handle(),b.handle());let binding=binding(&ah,&bh.local().name);
 let refs=std::array::from_fn::<_,3,_>(|_|Reference::fresh().unwrap());
 let mut pending=refs.map(|reference|request(&ah,&binding,reference));
 let inflight=||bh.peer_info(&ah.local().name).unwrap().receive_inflight_frames;
 // A single connection publishes in FIFO order. Charging the third frame
 // proves that the first two have been published even if the third is not yet ready.
 until(||inflight()==3);
 let mut batch=Vec::new();
 assert_eq!(b.receive_batch_timeout(Duration::from_secs(1),&mut batch,2).unwrap(),2);
 assert!(batch.iter().map(|value|value.reference).eq(refs[..2].iter().copied()));
 assert_eq!(inflight(),3);
 for incoming in batch.drain(..){reply(incoming).wait(Duration::from_secs(1)).unwrap();}
 assert_eq!(b.receive_batch_timeout(Duration::from_secs(1),&mut batch,2).unwrap(),1);
 assert_eq!(batch[0].reference,refs[2]);
 assert_eq!(inflight(),1);
 reply(batch.pop().unwrap()).wait(Duration::from_secs(1)).unwrap();
 for call in &mut pending{assert_reply(call);}
 assert_eq!(inflight(),0);
}
#[test]
fn cancelled_and_unclaimed_completions_release_budgets_and_credit(){
 let(a,b)=endpoints(1);let(ah,bh)=(a.handle(),b.handle());let target=binding(&ah,&bh.local().name);
 for arrived in [false,true] {
  for _ in 0..8 {
   let pending=request(&ah,&target,Reference::fresh().unwrap());let incoming=receive(&b);
   if arrived {
    reply(incoming).wait(Duration::from_secs(1)).unwrap();
    until(||!pending.alive.load(Ordering::Acquire));drop(pending);
   } else {drop(pending);reply(incoming).wait(Duration::from_secs(1)).unwrap();}
   until(||bh.peer_info(&ah.local().name).unwrap().reply_credit_frames==1);
   assert_eq!(ah.peer_info(&bh.local().name).unwrap().reply_inflight_frames,0);
   assert_eq!(ah.shared.request_bytes.load(Ordering::Acquire),0);
   assert!(lock(&ah.shared.waiting).is_empty());
  }
 }
 let mut pending=request(&ah,&target,Reference::fresh().unwrap());reply(receive(&b)).wait(Duration::from_secs(1)).unwrap();assert_reply(&mut pending);
}
#[test]
fn maintenance_reconnects_same_live_nodes_and_exports_without_replay(){
 let registry=crate::discovery::TestRegistry::start();
 let mut connector=crate::rpc_node::Config::new("a@localhost","b@localhost");
 connector.local_dev=true;connector.discovery=registry.address;connector.setup_timeout=Duration::from_secs(3);
 connector.liveness=LivenessConfig{interval:Duration::from_millis(250),timeout:Duration::from_secs(1)};
 connector.reconnect.initial=Duration::from_millis(50);connector.reconnect.maximum=Duration::from_millis(200);
 connector.reconnect.attempt_timeout=Duration::from_millis(300);
 let mut accepting=connector.clone();accepting.name="b@localhost".into();accepting.peer="a@localhost".into();accepting.accept=true;
 let first=thread::spawn(move||connector.start().unwrap());
 let exports=vec![ExportSpec{name:"counter".into(),actor_type:42,version:1,directory:[7;32],handlers:BTreeSet::from([1])}];
 let mut b=accepting.start_exported(exports).unwrap();let mut a=first.join().unwrap();
 let(ah,bh)=(a.endpoint.handle(),b.endpoint.handle());let old=binding(&ah,&bh.local().name);
 let local=ah.local().clone();let address=b.local_addr();
 let mut interrupted=request(&ah,&old,Reference::fresh().unwrap());let held=receive(&b.endpoint);
 health::close_peer(&ah.shared,&bh.local().name,old.connection_id,DownReason::TransportLost);
 until(||ah.peer_info(&bh.local().name).unwrap().reconnects>0&&bh.peer_info(&ah.local().name).unwrap().reconnects>0);
 assert_eq!(ah.local(),&local);assert_eq!(b.local_addr(),address);
 assert!(a.registration_info().registered&&b.registration_info().registered);
 assert_eq!(completion(&mut interrupted).into_result().unwrap_err(),Error::DeliveryUnknown);
 drop(held);assert!(!ah.binding_live(&old));
 let fresh=binding(&ah,&bh.local().name);assert_eq!(fresh.address,old.address);
 assert_ne!(fresh.connection_id,old.connection_id);
 let mut pending=request(&ah,&fresh,Reference::fresh().unwrap());
 reply(receive(&b.endpoint)).wait(Duration::from_secs(1)).unwrap();assert_reply(&mut pending);
 assert!(b.endpoint.receive_timeout(Duration::from_millis(40)).unwrap().is_none());
 a.shutdown();b.shutdown();
}
#[test]
fn simultaneous_calls_with_one_credit_do_not_block_reply_progress(){
 let(a,b)=endpoints(1);let(ah,bh)=(a.handle(),b.handle());
 ah.publish("counter",42,1,[7;32],BTreeSet::from([1])).unwrap();
 let to_b=binding(&ah,&bh.local().name);let to_a=binding(&bh,&ah.local().name);
 let mut first=request(&ah,&to_b,Reference::fresh().unwrap());
 let mut reverse=request(&bh,&to_a,Reference::fresh().unwrap());
 let at_b=receive(&b);let at_a=receive(&a);
 // This call is queued first but has no request credit. The reply to
 // reverse must bypass it using the independent response window.
 let mut queued=request(&ah,&to_b,Reference::fresh().unwrap());
 let back_to_a=reply(at_b);let back_to_b=reply(at_a);
 back_to_a.wait(Duration::from_secs(1)).unwrap();back_to_b.wait(Duration::from_secs(1)).unwrap();
 assert_reply(&mut first);assert_reply(&mut reverse);
 reply(receive(&b)).wait(Duration::from_secs(1)).unwrap();assert_reply(&mut queued);
}
#[test]
fn direct_and_queued_calls_preserve_fifo_and_exact_replies(){
 let(a,b)=endpoints(2);let(ah,bh)=(a.handle(),b.handle());let target=binding(&ah,&bh.local().name);
 let mut calls=(0..8).map(|serial|ah.request(&target,Reference::fresh().unwrap(),1,vec![serial;30],Duration::from_secs(3)).unwrap()).collect::<Vec<_>>();
 assert!(lock(&ah.shared.peers[&bh.local().name].state).batch_until.is_some());
 for (serial,pending) in calls.iter_mut().enumerate(){
  let incoming=receive(&b);assert_eq!(incoming.payload,vec![serial as u8;30]);
  reply(incoming).wait(Duration::from_secs(1)).unwrap();assert_reply(pending);
 }
 assert!(ah.handoff_stats().queued_submissions>0);
 let peer=&ah.shared.peers[&bh.local().name];
 until(||{let state=lock(&peer.state);peer.writes.load(Ordering::Acquire)==0&&state.credit.available().frames>0&&state.batch_until.is_none_or(|at|Instant::now()>=at)});
 let before=ah.handoff_stats().direct_submissions;
 let mut last=request(&ah,&target,Reference::fresh().unwrap());
 reply(receive(&b)).wait(Duration::from_secs(1)).unwrap();assert_reply(&mut last);
 assert_eq!(ah.handoff_stats().direct_submissions,before+1);
 assert!(b.receive_timeout(Duration::from_millis(20)).unwrap().is_none());
}
#[test]
fn monitor_node_reserves_notifications_beyond_diagnostic_overflow(){
 let(a,b)=endpoints(1);let(ah,bh)=(a.handle(),b.handle());
 let monitors=(0..128).map(|_|ah.monitor_node(&bh.local().name).unwrap()).collect::<Vec<_>>();
 assert!(matches!(ah.monitor_node(&bh.local().name),Err(Error::Full)));
 health::close_peer(&ah.shared,&bh.local().name,1,DownReason::HeartbeatTimeout);
 for id in 100..260{ah.record_connection_failure(NodeEvent::ConnectionFailed{peer:bh.local().clone(),visibility:crate::node::NodeVisibility::Visible,connection_id:id,reason:DownReason::TransportLost});}
 let journal=ah.take_events();assert!(journal.dropped>0);
 assert!(!journal.events.iter().any(|event|matches!(event,NodeEvent::NodeDown{connection_id:1,..})));
 assert!(matches!(ah.monitor_node(&bh.local().name),Err(Error::Full)));
 let claimed=monitors[0].try_claim().unwrap().unwrap();assert_eq!(claimed.event().reason,MonitorReason::Node(DownReason::HeartbeatTimeout));
 drop(claimed); // A cancelled delivery must restore the exact one-shot event.
 for monitor in &monitors{
  let claim=monitor.try_claim().unwrap().unwrap();assert_eq!(claim.event().connection_id,1);claim.commit();
  assert!(matches!(monitor.try_claim(),Err(Error::Closed)));
 }
 assert_eq!(ah.monitor_stats().local,0);
 let late=ah.monitor_node(&bh.local().name).unwrap();assert!(late.try_claim().unwrap().is_some());drop(late);
 assert_eq!(ah.monitor_stats().local,0);
}
fn monitor_event(monitor:&Monitor)->MonitorClaim{
 let mut claim=None;until(||{claim=monitor.try_claim().unwrap();claim.is_some()});claim.unwrap()
}
#[test]
fn monitor_remote_tracks_exact_export_and_cleans_demonitor(){
 let(a,b)=endpoints(1);let(ah,bh)=(a.handle(),b.handle());let old=binding(&ah,&bh.local().name);
 let monitor=ah.monitor_remote(&old,Duration::from_secs(2)).unwrap();until(||monitor.acknowledged());
 bh.unpublish_with_reason("counter",RemoteExit::Stopped);
 let event=monitor_event(&monitor);assert_eq!(event.event().reason,MonitorReason::Remote(RemoteExit::Stopped));
 assert_eq!(event.event().target,Some(old.address));assert_eq!(event.event().reason.kind(),"actor_down");event.commit();
 assert!(ah.peer_info(&bh.local().name).unwrap().connected);
 let address=bh.publish("counter",42,1,[7;32],BTreeSet::from([1])).unwrap();assert_ne!(address,old.address);
 let stale=ah.monitor_remote(&old,Duration::from_secs(2)).unwrap();
 let event=monitor_event(&stale);assert_eq!(event.event().reason,MonitorReason::Remote(RemoteExit::NoProcess));event.commit();
 let fresh=binding(&ah,&bh.local().name);let cancelled=ah.monitor_remote(&fresh,Duration::from_secs(2)).unwrap();
 until(||cancelled.acknowledged());assert_eq!(bh.monitor_stats().remote,1);drop(cancelled);
 until(||ah.monitor_stats().local==0&&bh.monitor_stats().remote==0);
}
#[test]
fn monitor_control_progresses_without_data_credit_and_fences_replacement(){
 let(a,b)=endpoints(1);let(ah,bh)=(a.handle(),b.handle());let old=binding(&ah,&bh.local().name);
 let _pending=request(&ah,&old,Reference::fresh().unwrap());let held=receive(&b);
 assert_eq!(ah.peer_info(&bh.local().name).unwrap().send_credit_frames,0);
 let removed=ah.monitor_remote(&old,Duration::from_secs(2)).unwrap();until(||removed.acknowledged());
 bh.unpublish("counter");let event=monitor_event(&removed);
 assert_eq!(event.event().reason.kind(),"export_down");event.commit();
 drop(held);
 bh.publish("counter",42,1,[7;32],BTreeSet::from([1])).unwrap();let fresh=binding(&ah,&bh.local().name);
 let remote=ah.monitor_remote(&fresh,Duration::from_secs(2)).unwrap();let node=ah.monitor_node(&bh.local().name).unwrap();until(||remote.acknowledged());
 health::close_peer(&ah.shared,&bh.local().name,1,DownReason::TransportLost);
 until(||ah.peer_info(&bh.local().name).unwrap().replace_ready&&bh.peer_info(&ah.local().name).unwrap().replace_ready);
 let(la,lb)=leases(ah.local(),bh.local(),3);ah.replace_lease(la).unwrap();bh.replace_lease(lb).unwrap();
 for monitor in [&node,&remote]{let event=monitor_event(monitor);assert_eq!(event.event().connection_id,1);assert_eq!(event.event().reason.kind(),"node_down");event.commit();}
 assert!(ah.peer_info(&bh.local().name).unwrap().connected);
}
#[test]
fn monitor_setup_timeout_reports_failure_and_reclaims_cleanup(){
 let(a,b)=identities();let(la,_held_raw_peer)=leases(&a,&b,1);
 let mut endpoint=Endpoint::start(a,vec![la]).unwrap();let handle=endpoint.handle();
 let binding=Binding{peer:b.name.clone(),connection_id:1,address:RemoteActor{slot:1,generation:1,owner:b.id,owner_epoch:b.incarnation},actor_type:42,version:1,directory:[7;32]};
 let monitor=handle.monitor_remote(&binding,Duration::from_millis(50)).unwrap();
 let event=monitor_event(&monitor);assert_eq!(event.event().reason,MonitorReason::SetupTimeout);assert_eq!(event.event().reason.kind(),"monitor_failed");event.commit();
 until(||handle.monitor_stats().local==0);
 assert!(handle.peer_info(&b.name).unwrap().connected);
 let at=Instant::now();endpoint.shutdown();assert!(at.elapsed()<Duration::from_secs(1),"silent peer blocked shutdown");
}
#[test]
fn link_owner_exit_reaches_target_and_unlink_never_invents_exit(){
 let(a,b)=endpoints(1);let(ah,bh)=(a.handle(),b.handle());let target=binding(&ah,&bh.local().name);
 let link=ah.link_remote(&target,55,Duration::from_secs(2)).unwrap();until(||link.acknowledged());
 link.owner_exited(RemoteExit::Failed).unwrap();drop(link);
 let mut exit=None;until(||{exit=bh.try_claim_link_exit(target.address).unwrap();exit.is_some()});
 let claim=exit.unwrap();assert_eq!(claim.recipient(),Some(target.address));assert_eq!(claim.event().target.unwrap().slot,55);
 assert_eq!(claim.event().address_kind,"actor");
 assert_eq!(claim.event().peer,ah.local().clone());assert_eq!(claim.event().reason,MonitorReason::Remote(RemoteExit::Failed));
 drop(claim);let claim=bh.try_claim_link_exit(target.address).unwrap().unwrap();claim.commit();
 until(||ah.monitor_stats().local==0&&bh.monitor_stats().remote==0);
 let unlinked=ah.link_remote(&target,56,Duration::from_secs(2)).unwrap();until(||unlinked.acknowledged());drop(unlinked);
 until(||ah.monitor_stats().local==0&&bh.monitor_stats().remote==0);
 assert!(bh.try_claim_link_exit(target.address).unwrap().is_none());
}
#[test]
fn link_target_exit_and_connection_loss_are_distinct_on_both_sides(){
 let(a,b)=endpoints(1);let(ah,bh)=(a.handle(),b.handle());let target=binding(&ah,&bh.local().name);
 let stopped=ah.link_remote(&target,77,Duration::from_secs(2)).unwrap();until(||stopped.acknowledged());
 bh.unpublish_with_reason("counter",RemoteExit::Stopped);
 let event=monitor_event(&stopped);assert_eq!(event.event().reason,MonitorReason::Remote(RemoteExit::Stopped));assert_eq!(event.event().address_kind,"export");event.commit();
 bh.publish("counter",42,1,[7;32],BTreeSet::from([1])).unwrap();let fresh=binding(&ah,&bh.local().name);
 let linked=ah.link_remote(&fresh,78,Duration::from_secs(2)).unwrap();until(||linked.acknowledged());
 health::close_peer(&ah.shared,&bh.local().name,1,DownReason::TransportLost);
 until(||ah.peer_info(&bh.local().name).unwrap().replace_ready&&bh.peer_info(&ah.local().name).unwrap().replace_ready);
 let(la,lb)=leases(ah.local(),bh.local(),3);ah.replace_lease(la).unwrap();bh.replace_lease(lb).unwrap();
 let origin=monitor_event(&linked);assert_eq!(origin.event().connection_id,1);assert_eq!(origin.event().reason.kind(),"node_down");origin.commit();
 let target_exit=bh.try_claim_link_exit(fresh.address).unwrap().unwrap();assert_eq!(target_exit.event().connection_id,2);
 assert_eq!(target_exit.event().reason.kind(),"node_down");assert_eq!(target_exit.event().target.unwrap().slot,78);target_exit.commit();
 assert_eq!(bh.monitor_stats().remote,0);
}
#[test]
fn control_prefix_never_makes_an_unsent_business_frame_delivery_unknown(){
 assert_eq!(io::data_progress(0,true,1),(0,0)); // partial credit, business untouched
 assert_eq!(io::data_progress(1,false,1),(0,0)); // credit only
 assert_eq!(io::data_progress(1,true,1),(0,1)); // next business frame partial
 assert_eq!(io::data_progress(2,true,1),(1,2)); // complete business then partial
 assert_eq!(io::data_progress(0,true,0),(0,1)); // ordinary partial data
}
#[test]
fn multi_peer_shards_accept_the_advertised_burst_before_consumption(){
 let(_,b)=identities();let mut incoming=vec![];let mut clients=vec![];
 for index in 0..8{
  let a=NodeIdentity::new(NodeName::parse(&format!("q{index}@localhost")).unwrap(),NodeId([index+3;16]),u64::from(index)+30).unwrap();
  let(la,lb)=leases(&a,&b,u64::from(index)*2+1);incoming.push(lb);
  clients.push(Endpoint::start(a,vec![la]).unwrap());
 }
 let server=Endpoint::start_exported(b,incoming,vec![ExportSpec{name:"counter".into(),actor_type:42,version:1,directory:[7;32],handlers:BTreeSet::from([1])}]).unwrap();
 assert_eq!(server.handle().reactor_count(),4.min(thread::available_parallelism().map_or(1,usize::from)));
 let mut pending=vec![];
 for client in &clients{
  let handle=client.handle();let target=binding(&handle,&server.handle().local().name);
  for _ in 0..16{pending.push(request(&handle,&target,Reference::fresh().unwrap()));}
 }
 // No application consumes requests until a burst larger than the old
 // endpoint-wide 64-slot queue has entered receive custody.
 until(||server.handle().peer_states().iter().map(|peer|peer.receive_inflight_frames).sum::<u64>()>=128);
 let mut receipts=vec![];for _ in 0..128{receipts.push(reply(receive(&server)));}
 for receipt in receipts{receipt.wait(Duration::from_secs(2)).unwrap();}
 for request in &mut pending{assert_reply(request);}
}
#[test]
fn bounded_replies_allow_more_pending_calls_and_reject_oversized_payloads(){
 let(a,b)=endpoints(64);let(ah,bh)=(a.handle(),b.handle());
 let target=binding(&ah,&bh.local().name);
 let timeout=Duration::from_secs(3);
 assert!(matches!(ah.request_with_reply_limit(&target,Reference::fresh().unwrap(),1,vec![],timeout,MAX_BODY+1),Err(Error::Limit)));
 let mut pending=(0..24).map(|sequence|ah.request_with_reply_limit(&target,Reference::fresh().unwrap(),1,vec![sequence],timeout,16).unwrap()).collect::<Vec<_>>();
 assert_eq!(ah.shared.request_bytes.load(Ordering::Acquire),24*wire::MAX_REJECTION);
 for sequence in 0..24{
  let incoming=receive(&b);assert_eq!(incoming.payload,[sequence]);
  assert!(incoming.reply(vec![sequence;if sequence==0{17}else{16}]).is_ok());
 }
 assert!(matches!(completion(&mut pending[0]).into_result(),Err(Error::Limit)));
 for(sequence,pending)in pending.iter_mut().enumerate().skip(1){
  assert!(matches!(completion(pending).into_result(),Ok(Answer::Reply(data)) if data==vec![sequence as u8;16]));
 }
 assert_eq!(ah.shared.request_bytes.load(Ordering::Acquire),0);
 assert_eq!(ah.peer_info(&bh.local().name).unwrap().reply_inflight_frames,0);
 assert!(ah.binding_live(&target));
}
#[test]
fn sharded_receivers_keep_each_peer_order_and_share_endpoint_shutdown(){
 let(_,server_id)=identities();let mut leases_for_server=vec![];let mut clients=vec![];
 for index in 0..5{
  let client_id=NodeIdentity::new(NodeName::parse(&format!("shard{index}@localhost")).unwrap(),NodeId([index+3;16]),u64::from(index)+30).unwrap();
  let(client,server)=leases(&client_id,&server_id,u64::from(index)*2+1);
  leases_for_server.push(server);clients.push(Endpoint::start(client_id,vec![client]).unwrap());
 }
 let exports=vec![ExportSpec{name:"counter".into(),actor_type:42,version:1,directory:[7;32],handlers:BTreeSet::from([1])}];
 let(mut server,shards)=Endpoint::start_flow_sharded(server_id,leases_for_server,exports,LivenessConfig::default(),CreditConfig::default(),BatchConfig::default()).unwrap();
 let owner=server.handle();
 assert_eq!(shards.len(),owner.reactor_count());
 assert_eq!(owner.incoming_slots(),5*64);
 let mut calls=vec![];
 for client in &clients{
  let handle=client.handle();let target=binding(&handle,&owner.local().name);
  for serial in 0..3{
   calls.push(handle.request(&target,Reference::fresh().unwrap(),1,vec![serial],Duration::from_secs(3)).unwrap());
  }
 }
 for(index,shard)in shards.iter().enumerate(){
  let mut next=owner.shared.peers.iter().filter(|(_,peer)|peer.ingress==index).map(|(name,_)|(name.clone(),0u8)).collect::<BTreeMap<_,_>>();
  for _ in 0..next.len()*3{
   let incoming=shard.receive_timeout(Duration::from_secs(2)).unwrap().unwrap();
   let serial=next.get_mut(&incoming.peer).expect("request stays on its peer's shard");
   assert_eq!(incoming.payload,[*serial]);*serial+=1;
   reply(incoming).wait(Duration::from_secs(2)).unwrap();
  }
  assert!(next.values().all(|serial|*serial==3));
 }
 for call in &mut calls{assert_reply(call);}
 assert!(owner.peer_states().iter().all(|peer|peer.receive_inflight_frames==0));
 server.shutdown();
 for shard in &shards{assert!(matches!(shard.try_receive(),Err(Error::Closed)));}
}

#[test]
fn default_small_requests_scale_past_sixteen_in_flight_and_settle_bytes(){
 let(a,b)=endpoints(64);let(ah,bh)=(a.handle(),b.handle());let target=binding(&ah,&bh.local().name);
 let timeout=Duration::from_secs(2);
 let mut pending=(0u8..32).map(|seq|ah.request(&target,Reference::fresh().unwrap(),1,vec![seq;64],timeout).unwrap()).collect::<Vec<_>>();
 assert!(ah.shared.request_bytes.load(Ordering::Acquire)<BYTE_BUDGET);
 for _ in 0..32{
  let incoming=receive(&b);let body=incoming.payload.clone();
  incoming.reply(body).map_err(|(error,_,_)|error).unwrap().wait(Duration::from_secs(1)).unwrap();
 }
 for(seq,mut item)in pending.drain(..).enumerate(){
  assert!(matches!(completion(&mut item).into_result(),Ok(Answer::Reply(bytes)) if bytes==vec![seq as u8;64]));
 }
 assert_eq!(ah.shared.request_bytes.load(Ordering::Acquire),0);
}

//! Credit-gated Actor transport ingress for bounded ucell-wire envelopes.
//! Must be driven by ReadEvent messages from a TcpReadReactor constructed
//! with bind_credit_controlled. A downstream Actor's mailbox is the
//! backpressure boundary; no external effect executes in this adapter.
use std::collections::{HashMap,HashSet,VecDeque};
use std::sync::Arc;
use ucell_app::VersionedActorRef;
use ucell_runtime::{ActorRef,SendError};
use ucell_wire::{WireEnvelope,WireRegistry};
use crate::read_reactor::{ReadError,ReadEvent,ReadHandle};
use crate::wire_frames::{WireDecoder,self};

#[derive(Debug)]
pub enum Error{
 UnknownConnection,DuplicateConnection,Capacity,Frame(wire_frames::Error),
 Reactor(ReadError),DownstreamClosed,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Admission{Armed,Backpressured,Closed}
struct Session{
 decoder:WireDecoder,
 pending:VecDeque<WireEnvelope>,
 /// True iff exactly one explicit read credit has been admitted since
 /// the preceding Accepted/Data event.
 credit_outstanding:bool,
 closed:bool,
}
enum Sink{
 Mailbox(ActorRef<WireEnvelope>),
 Versioned(VersionedActorRef,Arc<WireRegistry>),
}
impl Sink{
 fn try_send(&self,frame:WireEnvelope)->Result<(),SendError<WireEnvelope>>{
  match self{
   Self::Mailbox(actor)=>actor.try_send(frame),
   Self::Versioned(actor,registry)=>actor.try_send_wire(frame,Arc::clone(registry)),
  }
 }
}
pub struct WireIngress{
 handle:ReadHandle,
 downstream:Sink,
 sessions:HashMap<u64,Session>,
 close_pending:HashSet<u64>,
 max_sessions:usize,
 max_pending:usize,
}
impl WireIngress{
 pub fn new(
  handle:ReadHandle,downstream:ActorRef<WireEnvelope>,
  max_sessions:usize,max_pending_per_connection:usize
 )->Result<Self,Error>{
  if max_sessions==0||max_pending_per_connection==0{
   return Err(Error::Capacity);
  }
  Ok(Self{
   handle,downstream:Sink::Mailbox(downstream),sessions:HashMap::new(),
   close_pending:HashSet::new(),
   max_sessions,max_pending:max_pending_per_connection,
  })
 }
 /// Direct path into a versioned hot-upgradable Actor. The captured
 /// WireRegistry is used only when the Actor handles the message, under
 /// the same state lock that serializes schema migrations.
 pub fn new_versioned(
  handle:ReadHandle,downstream:VersionedActorRef,
  registry:Arc<WireRegistry>,
  max_sessions:usize,max_pending_per_connection:usize
 )->Result<Self,Error>{
  if max_sessions==0||max_pending_per_connection==0{
   return Err(Error::Capacity);
  }
  Ok(Self{
   handle,downstream:Sink::Versioned(downstream,registry),
   sessions:HashMap::new(),close_pending:HashSet::new(),max_sessions,max_pending:max_pending_per_connection,
  })
 }
 pub fn connections(&self)->usize{self.sessions.len()}
 pub fn pending_closes(&self)->usize{self.close_pending.len()}
 pub fn needs_retry(&self)->bool{
  !self.close_pending.is_empty()||self.sessions.values()
   .any(|s|s.closed||!s.credit_outstanding||!s.pending.is_empty())
 }
 fn close_or_defer(&mut self,connection:u64){
  match self.handle.close(connection){
   Ok(())|Err(ReadError::Closed)=>{},
   Err(ReadError::Full)|Err(ReadError::Io(_))=>{
    if !self.close_pending.contains(&connection)&&
       self.close_pending.len()>=self.max_sessions{
     // A malicious peer must not manufacture unbounded deferred close
     // state. Fail closed by stopping the entire listener/reactor.
     self.handle.stop();
     self.close_pending.clear();
    }else{
     self.close_pending.insert(connection);
    }
   }
  }
 }
 /// Must be called periodically by a host timer while needs_retry()
 /// is true. Covers downstream mailbox Full and a bounded reactor
 /// command queue temporarily refusing Close/Resume commands.
 pub fn retry_all(&mut self)->Result<usize,Error>{
  let closing:Vec<_>=self.close_pending.iter().copied().collect();
  for id in closing{
   match self.handle.close(id){
    Ok(())|Err(ReadError::Closed)=>{self.close_pending.remove(&id);},
    Err(ReadError::Full)|Err(ReadError::Io(_))=>{},
   }
  }
  let retry:Vec<_>=self.sessions.iter()
   .filter(|(_,s)|s.closed||!s.credit_outstanding||!s.pending.is_empty())
   .map(|(id,_)|*id).collect();
  let mut blocked=0;
  for id in retry{
   match self.retry(id){
    Ok(Admission::Backpressured)=>blocked+=1,
    Ok(Admission::Armed|Admission::Closed)=>{},
    Err(Error::Reactor(ReadError::Full))=>blocked+=1,
    Err(error)=>return Err(error),
   }
  }
  Ok(blocked+self.close_pending.len())
 }
 pub fn pending(&self,connection:u64)->Option<usize>{
  self.sessions.get(&connection).map(|s|s.pending.len())
 }
 /// Process one bounded ReadEvent. Never block an Actor scheduler worker.
 /// In the Backpressured state, call retry(connection) after the consumer
 /// makes progress. Do NOT hand out more TCP read credits until then.
 pub fn on_event(&mut self,event:ReadEvent)->Result<Admission,Error>{
  match event{
   ReadEvent::Accepted{connection,..}=>{
    if self.sessions.contains_key(&connection){return Err(Error::DuplicateConnection);}
    if self.sessions.len()>=self.max_sessions{
     self.close_or_defer(connection);
     return Err(Error::Capacity);
    }
    self.sessions.insert(connection,Session{
     decoder:WireDecoder::new(),pending:VecDeque::new(),
     credit_outstanding:false,closed:false,
    });
    self.retry(connection)
   }
   ReadEvent::Data{connection,bytes}=>{
    let parsed={
     let session=self.sessions.get_mut(&connection).ok_or(Error::UnknownConnection)?;
     if session.closed||!session.credit_outstanding{
      return Err(Error::UnknownConnection);
     }
     session.credit_outstanding=false;
     session.decoder.feed(&bytes)
    };
    let frames=match parsed{
     Ok(frames)=>frames,
     Err(error)=>{
      self.close_or_defer(connection);
      self.sessions.remove(&connection);
      return Err(Error::Frame(error));
     }
    };
    let session=self.sessions.get_mut(&connection).ok_or(Error::UnknownConnection)?;
    if session.pending.len().checked_add(frames.len())
      .is_none_or(|n|n>self.max_pending){
     self.close_or_defer(connection);
     self.sessions.remove(&connection);
     return Err(Error::Capacity);
    }
    session.pending.extend(frames);
    self.retry(connection)
   }
   ReadEvent::Closed{connection,..}=>{
    let Some(session)=self.sessions.get_mut(&connection) else{
     return Err(Error::UnknownConnection);
    };
    session.closed=true;
    session.credit_outstanding=false;
    // A partial final frame is a protocol error, not a complete message.
    if !session.decoder.is_idle(){
     self.sessions.remove(&connection);
     return Err(Error::Frame(wire_frames::Error::InvalidWire(
      ucell_wire::Error::Truncated
     )));
    }
    self.retry(connection)
   }
  }
 }
 /// Try flushing each pending canonical envelope to the target Actor.
 /// A saturated target mailbox leaves exact owned messages in FIFO order.
 pub fn retry(&mut self,connection:u64)->Result<Admission,Error>{
  if !self.sessions.contains_key(&connection){return Err(Error::UnknownConnection);}
  loop{
   // Take one owned message with a short session borrow. Neither Actor
   // admission nor a rejected native callback may hold this mutable
   // borrow when a session needs to be closed/replaced.
   let frame=self.sessions.get_mut(&connection)
    .and_then(|session|session.pending.pop_front());
   let Some(frame)=frame else{break};
   match self.downstream.try_send(frame){
    Ok(())=>{},
    Err(SendError::Full(frame))=>{
     self.sessions.get_mut(&connection).expect("session owned")
      .pending.push_front(frame);
     return Ok(Admission::Backpressured);
    }
    Err(SendError::Closed(_)|SendError::RuntimeStopped(_))=>{
     // Release the session and any owned frame bytes BEFORE attempting
     // to submit a reactor Close command.
     self.sessions.remove(&connection);
     self.close_or_defer(connection);
     return Err(Error::DownstreamClosed);
    }
   }
  }
  let session=self.sessions.get(&connection).expect("session owned");
  if session.closed{
   self.sessions.remove(&connection);
   return Ok(Admission::Closed);
  }
  if !session.credit_outstanding{
   // Preserve retryability if the bounded reactor command queue is
   // full: the credit is published only after successful admission.
   self.handle.resume(connection).map_err(Error::Reactor)?;
   self.sessions.get_mut(&connection).expect("session owned")
    .credit_outstanding=true;
  }
  Ok(Admission::Armed)
 }
 /// Explicitly discard a session. The corresponding socket Close command
 /// is bounded/nonblocking and may return Full; callers can retry it.
 pub fn close(&mut self,connection:u64)->Result<(),Error>{
  self.handle.close(connection).map_err(Error::Reactor)?;
  self.sessions.remove(&connection);
  Ok(())
 }
}
#[cfg(test)]
mod tests{
 use super::*;
 use std::collections::BTreeMap;
 use std::net::TcpStream;
 use std::io::Write;
 use std::sync::{Arc,Mutex,mpsc};
 use std::time::Duration;
 use ucell_runtime::{ActorDecision,Runtime};
 use ucell_schema::Value;
 fn wire(id:u128)->WireEnvelope{
  WireEnvelope{actor_type_id:42,schema_version:1,
   handler_id:7,request_id:id,
   arguments:Value::Record(BTreeMap::from([(1,Value::I64(7))]))}
 }
 #[test]
 fn versioned_actor_receives_old_wire_messages_across_live_migration(){
  use ucell_app::{self,GuestError,GuestProgram};
  use ucell_code_lifetime::CodeImage;
  use ucell_schema::{Schema,Field,Kind,decode};
  use std::sync::mpsc::SyncSender;
  fn program(version:u32,committed:SyncSender<i64>)->Arc<GuestProgram>{
   let mut fields=vec![Field{id:1,name:"counter".into(),
    kind:Kind::I64,default:None}];
   if version>1{
    fields.push(Field{id:2,name:"active".into(),kind:Kind::Bool,
     default:Some(Value::Bool(true))});
   }
   Arc::new(GuestProgram::new(
    Arc::new(CodeImage::new(
     version as u64,[version as u8;32],version,()
    )),
    Schema{type_id:42,version,fields},
    move|_actor,state,message|{
     let Value::Record(args)=message else{return Err(GuestError::Rejected)};
     if args.get(&0)!=Some(&Value::U64(7)){
      return Err(GuestError::Rejected);
     }
     let Some(Value::I64(delta))=args.get(&1) else{
      return Err(GuestError::Rejected);
     };
     let Value::Record(fields)=state else{return Err(GuestError::Rejected)};
     let Some(Value::I64(value))=fields.get_mut(&1) else{
      return Err(GuestError::Rejected);
     };
     *value=value.checked_add(*delta).ok_or(GuestError::Rejected)?;
     committed.send(*value).map_err(|_|GuestError::Rejected)?;
     Ok(Value::I64(*value))
    }
   ).unwrap())
  }
  let runtime=Runtime::new(4,8).unwrap();
  let (committed,results)=mpsc::sync_channel(8);
  let actor=ucell_app::spawn(
   &runtime,16,program(1,committed.clone()),
   Value::Record(BTreeMap::from([(1,Value::I64(0))]))
  ).unwrap();
  let registry=Arc::new(WireRegistry::new());
  registry.register(42,7,Schema{type_id:42,version:1,
   fields:vec![Field{id:1,name:"delta".into(),kind:Kind::I64,default:None}]
  }).unwrap();
  registry.register(42,7,Schema{type_id:42,version:2,
   fields:vec![
    Field{id:1,name:"delta".into(),kind:Kind::I64,default:None},
    Field{id:2,name:"notify".into(),kind:Kind::Bool,
     default:Some(Value::Bool(false))}
   ]
  }).unwrap();
  let shared=Arc::new(Mutex::new(None::<WireIngress>));
  let sink=Arc::clone(&shared);
  let network_actor=runtime.spawn(16,move|event:ReadEvent,_|{
   sink.lock().unwrap().as_mut().unwrap().on_event(event).unwrap();
   ActorDecision::Continue
  }).unwrap();
  let mut server=crate::read_reactor::TcpReadReactor::bind_credit_controlled(
   "127.0.0.1:0",network_actor,4,4096,16
  ).unwrap();
  *shared.lock().unwrap()=Some(
   WireIngress::new_versioned(server.handle(),actor.clone(),registry,4,32).unwrap()
  );
  let mut client=TcpStream::connect(server.local_addr()).unwrap();
  let old=wire(1);
  client.write_all(&wire_frames::encode(&old).unwrap()).unwrap();
  assert_eq!(results.recv_timeout(Duration::from_secs(2)).unwrap(),7);
  actor.migrate_additive(program(2,committed)).unwrap();
  let next=WireEnvelope{request_id:2,..old};
  client.write_all(&wire_frames::encode(&next).unwrap()).unwrap();
  assert_eq!(results.recv_timeout(Duration::from_secs(2)).unwrap(),14);
  let Value::Record(state)=decode(&actor.snapshot().unwrap()).unwrap() else{
   panic!("expected Actor Record")
  };
  assert_eq!(state.get(&1),Some(&Value::I64(14)));
  assert_eq!(state.get(&2),Some(&Value::Bool(true)));
  server.shutdown();
 }
 #[test]
 fn retry_all_is_idle_when_every_connection_has_a_credit(){
  let runtime=Runtime::new(2,8).unwrap();
  let target=runtime.spawn(16,|_frame:WireEnvelope,_|ActorDecision::Continue).unwrap();
  let read_actor=runtime.spawn(16,|_event:ReadEvent,_|ActorDecision::Continue).unwrap();
  let mut server=crate::read_reactor::TcpReadReactor::bind_credit_controlled(
   "127.0.0.1:0",read_actor,4,1024,8
  ).unwrap();
  let mut ingress=WireIngress::new(server.handle(),target,4,32).unwrap();
  assert_eq!(ingress.retry_all().unwrap(),0);
  assert!(!ingress.needs_retry());
  server.shutdown();
 }
 #[test]
 fn framed_actor_messages_cross_real_credit_controlled_tcp(){
  let runtime=Runtime::new(2,8).unwrap();
  let (tx,rx)=mpsc::sync_channel(8);
  let target=runtime.spawn(8,move|env:WireEnvelope,_|{
   tx.send(env).unwrap();ActorDecision::Continue
  }).unwrap();
  let shared=Arc::new(Mutex::new(None::<WireIngress>));
  let sink=Arc::clone(&shared);
  let reader=runtime.spawn(8,move|event:ReadEvent,_|{
   sink.lock().unwrap().as_mut().unwrap().on_event(event).unwrap();
   ActorDecision::Continue
  }).unwrap();
  let mut server=crate::read_reactor::TcpReadReactor::bind_credit_controlled(
   "127.0.0.1:0",reader,4,4096,8
  ).unwrap();
  *shared.lock().unwrap()=Some(WireIngress::new(server.handle(),target,4,32).unwrap());
  let mut client=TcpStream::connect(server.local_addr()).unwrap();
  let first=wire(100);
  let second=wire(200);
  let mut bytes=wire_frames::encode(&first).unwrap();
  bytes.extend_from_slice(&wire_frames::encode(&second).unwrap());
  client.write_all(&bytes).unwrap();
  assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(),first);
  assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(),second);
  server.shutdown();
 }
}

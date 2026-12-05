//! Bounded, non-I/O producers for live service logs and terminal failures.
//! Events own metadata/data bytes only, never frames or CodeImage pins.
use std::{collections::VecDeque,sync::{Mutex,atomic::{AtomicBool,Ordering}}};
use crate::owned_async::FrameLocation;
const MAX_BYTES:usize=256*1024;
const MAX_EVENTS:usize=256;
const MAX_LOGS:usize=192;
pub(crate) const LOG_CHUNK:usize=8192;
pub(crate) fn clipped(text:&str,limit:usize)->String{let mut end=text.len().min(limit);while !text.is_char_boundary(end){end-=1;}text[..end].into()}
#[derive(Clone,Debug)]
pub struct Turn{pub actor_id:u64,pub actor_type:u128,pub handler_id:u32,pub handler:String,pub invocation:u64,pub version:u64,pub schema:u32,pub release:[u8;32],pub native:bool}
#[derive(Clone,Debug)]
pub enum Kind{Log{offset:usize,text:String},Failure{error:String,phase:&'static str,stack:Vec<FrameLocation>}}
#[derive(Clone,Debug)]
pub struct Event{pub sequence:u64,pub turn:Turn,pub kind:Kind}
#[derive(Default)]
pub struct Batch{pub events:Vec<Event>,pub lost_logs:u64,pub lost_failures:u64}
#[derive(Default)]
struct State{queue:VecDeque<(Event,usize)>,bytes:usize,logs:usize,sequence:u64,lost_logs:u64,lost_failures:u64}
#[derive(Default)]
pub struct Journal{pub(crate) trace:std::sync::Arc<crate::scheduled_actor::observer_trace::Trace>,enabled:AtomicBool,state:Mutex<State>}
impl Journal{
 pub fn enable(&self){self.enabled.store(true,Ordering::Release);}
 pub fn disable(&self){self.enabled.store(false,Ordering::Release);let mut state=crate::lock(&self.state);state.queue.clear();state.bytes=0;state.logs=0;}
 pub(crate) fn enabled(&self)->bool{self.enabled.load(Ordering::Acquire)}
 pub(crate) fn publish(&self,turn:Turn,kind:Kind){
  if !self.enabled(){return;}
  let log=matches!(kind,Kind::Log{..});let size=std::mem::size_of::<Event>()+turn.handler.len()+match &kind{Kind::Log{text,..}=>text.len(),Kind::Failure{error,stack,..}=>error.len()+stack.iter().map(|frame|std::mem::size_of::<FrameLocation>()+frame.function.len()+frame.waiting_for.as_ref().map_or(0,String::len)).sum::<usize>()};
  let mut state=crate::lock(&self.state);if !self.enabled(){return;}
  let Some(sequence)=state.sequence.checked_add(1)else{if log{state.lost_logs=state.lost_logs.saturating_add(1);}else{state.lost_failures=state.lost_failures.saturating_add(1);}return;};state.sequence=sequence;
  if log&&(state.logs>=MAX_LOGS||state.bytes+size>MAX_BYTES||state.queue.len()>=MAX_EVENTS){state.lost_logs=state.lost_logs.saturating_add(1);return;}
  // Terminal failures may displace logs, then the oldest failure. Every loss
  // is reported explicitly; a logging burst cannot erase all failure context.
  while !log&&(state.bytes+size>MAX_BYTES||state.queue.len()>=MAX_EVENTS){
   let index=state.queue.iter().position(|(event,_)|matches!(event.kind,Kind::Log{..})).unwrap_or(0);
   let Some((removed,bytes))=state.queue.remove(index)else{break;};state.bytes-=bytes;
   if matches!(removed.kind,Kind::Log{..}){state.logs-=1;state.lost_logs=state.lost_logs.saturating_add(1);}else{state.lost_failures=state.lost_failures.saturating_add(1);}
  }
  if size>MAX_BYTES{state.lost_failures=state.lost_failures.saturating_add(1);return;}
  state.bytes+=size;state.logs+=usize::from(log);state.queue.push_back((Event{sequence,turn,kind},size));
 }
 pub fn drain(&self)->Batch{let mut state=crate::lock(&self.state);let batch=Batch{events:state.queue.drain(..).map(|(event,_)|event).collect(),lost_logs:std::mem::take(&mut state.lost_logs),lost_failures:std::mem::take(&mut state.lost_failures)};state.bytes=0;state.logs=0;batch}
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]
 fn frozen_live_events_are_bounded_prioritize_failures_and_report_loss(){
  let journal=Journal::default();journal.enable();let turn=Turn{actor_id:1,actor_type:1,handler_id:1,handler:"Run".into(),invocation:1,version:1,schema:1,release:[0;32],native:false};
  for index in 0..500{journal.publish(turn.clone(),Kind::Log{offset:index,text:"x".repeat(LOG_CHUNK)});}
  journal.publish(turn.clone(),Kind::Failure{error:"failure".into(),phase:"execute",stack:vec![]});
  let state=crate::lock(&journal.state);assert!(state.bytes<=MAX_BYTES);assert!(state.queue.len()<=MAX_EVENTS);drop(state);
  let batch=journal.drain();assert!(batch.lost_logs>0);assert_eq!(batch.lost_failures,0);assert!(matches!(batch.events.last().unwrap().kind,Kind::Failure{..}));assert!(batch.events.windows(2).all(|pair|pair[0].sequence<pair[1].sequence));assert!(journal.drain().events.is_empty());
  journal.disable();journal.publish(turn,Kind::Log{offset:0,text:"disabled".into()});assert!(journal.drain().events.is_empty());
 }
}

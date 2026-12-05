//! Opt-in handoff diagnostics. Default builds have no clocks or counters.
#[derive(Clone,Copy)]
pub enum Stage{ProducerQueue,SocketAck,BusinessQueue,SocketQueue,CallerWake,RequestSubmit,BusinessWake,ConsumerPoll,BackgroundPoll,CallerNotify,IdleWrite,SocketRead,RequestEncode,PacketDecode,PeerLock,ReceivePacket,ReplyMatch,CompletionPublish,CreditRelease}
pub struct Sample{pub name:&'static str,pub count:u64,pub nanos:u64}
const NAMES:[&str;19]=["producer_queue","socket_ack_inclusive","business_queue","socket_queue","caller_wake","request_submit_inclusive","business_unpark","consumer_poll_inclusive","background_poll_inclusive","caller_callback","idle_socket_write","socket_read","packet_encode","packet_decode","receive_peer_lock","receive_packet_inclusive","reply_match_inclusive","completion_publish","credit_release_inclusive"];
#[cfg(feature="handoff-profile")]
mod enabled{
 use super::*;use std::time::Instant;use std::sync::atomic::{AtomicU64,Ordering};
 struct Metric{count:AtomicU64,nanos:AtomicU64}
 static METRICS:[Metric;19]=[const{Metric{count:AtomicU64::new(0),nanos:AtomicU64::new(0)}};19];
 pub struct Marker(Instant);
 impl Marker{
  pub fn new()->Self{Self(Instant::now())}
  pub fn record(&self,stage:Stage){let m=&METRICS[stage as usize];m.nanos.fetch_add(self.0.elapsed().as_nanos()as u64,Ordering::Relaxed);m.count.fetch_add(1,Ordering::Relaxed);}
 }
 pub fn reset(){for m in &METRICS{m.count.store(0,Ordering::Relaxed);m.nanos.store(0,Ordering::Relaxed);}}
 pub fn snapshot()->Vec<Sample>{METRICS.iter().enumerate().map(|(i,m)|Sample{name:NAMES[i],count:m.count.load(Ordering::Relaxed),nanos:m.nanos.load(Ordering::Relaxed)}).collect()}
}
#[cfg(feature="handoff-profile")]pub use enabled::*;
#[cfg(not(feature="handoff-profile"))]pub struct Marker;
#[cfg(not(feature="handoff-profile"))]impl Marker{#[inline(always)]pub fn new()->Self{Self}#[inline(always)]pub fn record(&self,_:Stage){}}
#[cfg(not(feature="handoff-profile"))]pub fn reset(){}
#[cfg(not(feature="handoff-profile"))]pub fn snapshot()->Vec<Sample>{let _=NAMES;vec![]}
impl Default for Marker{fn default()->Self{Self::new()}}

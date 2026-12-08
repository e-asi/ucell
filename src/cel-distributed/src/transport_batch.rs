//! Bounded gather writes with exact frame-boundary failure accounting.
use super::*;
pub const MAX_BATCH_MESSAGES: usize = 512;
pub const MAX_BATCH_BYTES: usize = usize::MAX;
#[derive(Debug)]
pub struct BatchFailure{
 pub error:TransportError,
 /// Complete local socket writes; never a remote consumption proof.
 pub completed:Vec<SendReceipt>,
 /// The next frame has a partially written prefix; later frames are unsent.
 pub partial:bool,
}
impl PeerConnection{
 pub(crate) fn submit_idle_owned(&self,messages:Vec<Message>,ack:reactor::Ack)->std::result::Result<Option<reactor::Immediate>,reactor::SubmissionFailure>{
  if let Some(relay)=lock_relay(self){relay.submit_idle(self,messages,ack)}else{Err(reactor::SubmissionFailure{failure:BatchFailure{error:TransportError::Rejected(RejectReason::SessionMismatch),completed:vec![],partial:false},messages,ack})}
 }
 #[cfg(test)]
 pub(crate) fn submit_batch_owned(&self,messages:Vec<Message>,ack:reactor::Ack)->std::result::Result<(),reactor::SubmissionFailure>{
  if let Some(relay)=lock_relay(self){relay.submit(self,messages,ack)}else{Err(reactor::SubmissionFailure{failure:BatchFailure{error:TransportError::Rejected(RejectReason::SessionMismatch),completed:vec![],partial:false},messages,ack})}
 }
 pub fn send_batch(&self,messages:&[&Message])->std::result::Result<Vec<SendReceipt>,BatchFailure>{
  if let Some(relay)=lock_relay(self){return relay.send(self,messages.iter().map(|message|(*message).clone()).collect());}
  let before=|error|BatchFailure{error,completed:Vec::new(),partial:false};
  self.ensure_open(Operation::Send).map_err(before)?;
  if messages.is_empty(){return Ok(Vec::new());}
  if messages.len()>MAX_BATCH_MESSAGES{return Err(before(TransportError::Rejected(RejectReason::Limits)));}
  let mut encoded=Vec::with_capacity(messages.len());let mut headers=Vec::with_capacity(messages.len());let mut lengths=Vec::with_capacity(messages.len());let mut total=0usize;
  for message in messages{
   if message.origin!=self.info.local.id||message.destination.owner!=self.info.peer.id{return Err(before(TransportError::Rejected(RejectReason::OutgoingRoute)));}
   let size=crate::HEADER.checked_add(message.payload.len()).ok_or_else(||before(TransportError::Rejected(RejectReason::Limits)))?;
   if size>self.send_limits.max_frame_bytes as usize{return Err(before(TransportError::Backpressure(Backpressure::FrameBytes{size,limit:self.send_limits.max_frame_bytes as usize})));}
   let wire=FRAME_PREFIX+ENVELOPE+size;total=total.checked_add(wire).ok_or_else(||before(TransportError::Rejected(RejectReason::Limits)))?;
   if messages.len()>1&&total>MAX_BATCH_BYTES{return Err(before(TransportError::Rejected(RejectReason::Limits)));}
   encoded.push(encode_with(message,self.integrity()).map_err(|error|before(TransportError::Rejected(RejectReason::Codec(error))))?);
   headers.push(support::frame_header(self.info.key,size).map_err(before)?);lengths.push((size,wire));
  }
  let mut channel=match self.send.try_lock(){
   Ok(channel)=>channel,Err(TryLockError::WouldBlock)=>return Err(before(TransportError::Backpressure(Backpressure::DirectionBusy(Direction::Send)))),
   Err(TryLockError::Poisoned(_))=>return Err(before(self.fail::<()>(TransportError::Disconnected{operation:Operation::Send,transferred:0}).unwrap_err())),
  };
  self.ensure_open(Operation::Send).map_err(before)?;
  if lock_relay(self).is_some(){return Err(before(TransportError::Backpressure(Backpressure::DirectionBusy(Direction::Send))));}
  if !self.credit_stream.load(Ordering::Acquire){
   if channel.frames.checked_add(messages.len() as u64).is_none_or(|frames|frames>self.send_limits.max_session_frames){return Err(before(TransportError::Backpressure(Backpressure::FrameQuota(Direction::Send))));}
   if channel.bytes.checked_add(total as u64).is_none_or(|bytes|bytes>self.send_limits.max_session_bytes){return Err(before(TransportError::Backpressure(Backpressure::ByteQuota(Direction::Send))));}
  }
  let deadline=support::deadline(self.options.write_timeout).map_err(before)?;
  let buffers=headers.iter().zip(&encoded).flat_map(|(header,body)|[header.as_slice(),body.as_slice()]).collect::<Vec<_>>();
  let sent=support::write_slices(&mut channel.stream,&buffers,deadline);
  let written=sent.as_ref().copied().unwrap_or_else(|error|error.transferred());
  let mut offset=0;let mut completed=Vec::new();
  for (size,wire) in lengths{
   if offset+wire>written{break;}
   offset+=wire;channel.frames=channel.frames.saturating_add(1);channel.bytes=channel.bytes.saturating_add(wire as u64);
   completed.push(SendReceipt{session:self.info.key,frame_number:channel.frames,message_bytes:size,wire_bytes:wire});
  }
  self.counters.sent_frames.store(channel.frames,Ordering::Release);self.counters.sent_bytes.store(channel.bytes,Ordering::Release);
  match sent{Ok(_)=>Ok(completed),Err(error)=>{let partial=written>offset;let error=self.fail::<()>(error).unwrap_err();Err(BatchFailure{error,completed,partial})}}
 }
 #[cfg(test)]
 pub(crate) fn send_batch_owned(&self,messages:Vec<Message>)->std::result::Result<Vec<SendReceipt>,BatchFailure>{
  if let Some(relay)=lock_relay(self){relay.send(self,messages)}else{self.send_batch(&messages.iter().collect::<Vec<_>>())}
 }
 pub(crate) fn send_batch_reusing(&self,messages:Vec<Message>,receipt:&mut super::receipt::Receipt)->std::result::Result<Vec<SendReceipt>,BatchFailure>{
  if let Some(relay)=lock_relay(self){relay.send_reusing(self,messages,receipt)}else{self.send_batch(&messages.iter().collect::<Vec<_>>())}
 }
}

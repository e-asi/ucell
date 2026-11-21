//! Read-only node diagnostics. Sampling never resolves, connects or retries
//! an application request, and never reads credentials.
use ucell_distributed::{rpc,rpc_node::{Node,Config,RegistrationObserver}};
#[derive(Clone)]
pub(crate) struct Source{handle:rpc::Observer,registration:RegistrationObserver,listen:String,advertise:String,discovery:String,peer_discovery:String,export:String,authentication:&'static str}
impl Source{
 pub(crate) fn new(node:&Node,config:&Config,export:&str)->Self{Self{handle:node.endpoint.handle().observer(),registration:node.registration_observer(),listen:node.local_addr().to_string(),advertise:node.advertised_addr().unwrap_or(node.local_addr()).to_string(),discovery:config.discovery.to_string(),peer_discovery:config.peer_discovery.unwrap_or(config.discovery).to_string(),export:export.into(),authentication:if config.local_dev{"local-dev"}else{"cookie-handshake-only"}}}
 pub(crate) fn encode(&self)->Result<String,()>{
  let q=crate::cli::quote_json;let registration=self.registration.info();let snapshot=self.handle.snapshot();let stats=snapshot.reactor.as_ref();
  let mut text=format!("{{\"event\":\"node_status\",\"node\":{},\"incarnation\":\"{}\",\"closed\":{},\"transport\":\"tcp\",\"authentication\":{},\"listen\":{},\"advertise\":{},\"discovery\":{},\"peerDiscovery\":{},\"export\":{},\"registration\":{{\"registered\":{},\"generation\":{},\"attempts\":\"{}\",\"recoveries\":\"{}\",\"retryInMs\":{},\"lastError\":{}}},\"reactor\":{{\"active\":{},\"sendBytes\":{},\"receiveBytes\":{},\"incomingSlots\":{}}},\"peers\":[",q(snapshot.local.name.as_str())?,snapshot.local.incarnation,snapshot.closed,q(self.authentication)?,q(&self.listen)?,q(&self.advertise)?,q(&self.discovery)?,q(&self.peer_discovery)?,q(&self.export)?,registration.registered,registration.generation.map_or_else(||"null".into(),|n|format!("\"{n}\"")),registration.attempts,registration.recoveries,registration.retry_in_ms,registration.last_error.map(q).transpose()?.unwrap_or_else(||"null".into()),stats.map_or(0,|r|r.active),stats.map_or(0,|r|r.send_bytes),stats.map_or(0,|r|r.receive_bytes),snapshot.incoming_slots);
  for(index,peer)in snapshot.peers.iter().enumerate(){
   if index>0{text.push(',');}
   text.push_str(&format!("{{\"name\":{},\"connected\":{},\"connectionId\":\"{}\",\"incarnation\":\"{}\",\"reason\":{},\"receivedAgoMs\":{},\"reconnectAttempts\":\"{}\",\"reconnects\":\"{}\",\"retryInMs\":{},\"retryError\":{},\"credit\":{{\"sendFrames\":{},\"sendBytes\":{},\"receiveInflightFrames\":{},\"receiveInflightBytes\":{},\"replyFrames\":{},\"replyBytes\":{},\"replyInflightFrames\":{},\"replyInflightBytes\":{}}}}}",q(peer.peer.name.as_str())?,peer.connected,peer.connection_id,peer.peer.incarnation,peer.reason.map(rpc::reason_name).map(q).transpose()?.unwrap_or_else(||"null".into()),peer.received_ago_ms,peer.reconnect_attempts,peer.reconnects,peer.retry_in_ms,peer.retry_error.map(q).transpose()?.unwrap_or_else(||"null".into()),peer.send_credit_frames,peer.send_credit_bytes,peer.receive_inflight_frames,peer.receive_inflight_bytes,peer.reply_credit_frames,peer.reply_credit_bytes,peer.reply_inflight_frames,peer.reply_inflight_bytes));
  }
  text.push_str("],\"exports\":[");
  for(index,binding)in snapshot.exports.iter().enumerate(){if index>0{text.push(',');}text.push_str(&format!("{{\"actorSlot\":\"{}\",\"generation\":\"{}\",\"schemaVersion\":{},\"directory\":{}}}",binding.address.slot,binding.address.generation,binding.version,q(&crate::spawn::release_hex(&binding.directory))?));}
  text.push_str("]}");Ok(text)
 }
}

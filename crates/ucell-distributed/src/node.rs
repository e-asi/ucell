//! Named runtime identities and a transport-independent connection lifecycle.
//!
//! This borrows the distinction between visible/hidden connections and
//! nodeup/nodedown from Distributed Erlang, not its wire protocol. Discovery
//! records locate a listener; they do not authenticate it or prove liveness.
//! A lost connection does not establish that any remote Actor has died.
use std::fmt;
use std::net::{Ipv4Addr,Ipv6Addr};
use std::str::FromStr;
use std::sync::atomic::{AtomicU64,Ordering};
use crate::NodeId;

pub const MAX_NODE_NAME_BYTES:usize=255;

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum NodeError{
 NameTooLong,InvalidName,InvalidHost,ZeroIncarnation,InvalidVisibility,
 Entropy,InvalidTransition,StaleConnection,ConnectionCounterExhausted,PeerMismatch,
}
impl fmt::Display for NodeError{
 fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{
  let reason=match self{
   Self::NameTooLong=>"node name exceeds 255 bytes",
   Self::InvalidName=>"node name requires one ASCII name@host with an alphanumeric, _ or - alive name",
   Self::InvalidHost=>"node host requires a DNS-style name, IPv4 address or bracketed IPv6 address without a port",
   Self::ZeroIncarnation=>"node incarnation must be nonzero",
   Self::InvalidVisibility=>"unknown node visibility value",
   Self::Entropy=>"could not obtain a fresh node identity from operating-system entropy",
   Self::InvalidTransition=>"invalid node connection state transition",
   Self::StaleConnection=>"event belongs to a different node connection session",
   Self::ConnectionCounterExhausted=>"node connection session identifiers exhausted",
   Self::PeerMismatch=>"connected peer differs from the expected node identity",
  };
  f.write_str(reason)
 }
}
impl std::error::Error for NodeError{}

/// A bounded, exact textual identity, separate from any socket address.
///
/// UCell's initial naming profile is ASCII. Name spelling is preserved:
/// there is no implicit DNS lookup, case folding, short/long-name expansion,
/// URI decoding or name-to-NodeId conversion. Ports belong to discovery.
#[derive(Debug,Clone,PartialEq,Eq,PartialOrd,Ord,Hash)]
pub struct NodeName(std::sync::Arc<str>);
impl NodeName{
 pub fn parse(value:&str)->Result<Self,NodeError>{
  validate_name(value)?;Ok(Self(value.into()))
 }
 pub fn as_str(&self)->&str{&self.0}
 pub fn alive_name(&self)->&str{self.0.split_once('@').expect("validated node name").0}
 pub fn host(&self)->&str{self.0.split_once('@').expect("validated node name").1}
 pub fn validate(&self)->Result<(),NodeError>{validate_name(&self.0)}
}
impl fmt::Display for NodeName{
 fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{f.write_str(self.as_str())}
}
impl FromStr for NodeName{
 type Err=NodeError;
 fn from_str(value:&str)->Result<Self,Self::Err>{Self::parse(value)}
}
impl TryFrom<&str> for NodeName{
 type Error=NodeError;
 fn try_from(value:&str)->Result<Self,Self::Error>{Self::parse(value)}
}
fn validate_name(value:&str)->Result<(),NodeError>{
 if value.len()>MAX_NODE_NAME_BYTES{return Err(NodeError::NameTooLong);}
 let (name,host)=value.split_once('@').ok_or(NodeError::InvalidName)?;
 if !value.is_ascii()||name.is_empty()||host.is_empty()||host.contains('@')||
  !name.bytes().all(|byte|byte.is_ascii_alphanumeric()||matches!(byte,b'_'|b'-')){
  return Err(NodeError::InvalidName);
 }
 let valid_host=if let Some(address)=host.strip_prefix('[').and_then(|host|host.strip_suffix(']')){
  address.parse::<Ipv6Addr>().is_ok()
 }else if host.parse::<Ipv4Addr>().is_ok(){true}else{
  // A trailing root dot is accepted as part of the exact name. DNS-style
  // syntax is not a claim that the host exists or resolves to an endpoint.
  let host=host.strip_suffix('.').unwrap_or(host);
  !host.is_empty()&&host.len()<=253&&host.split('.').all(|label|
   !label.is_empty()&&label.len()<=63&&
   label.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)&&
   label.as_bytes().last().is_some_and(u8::is_ascii_alphanumeric)&&
   label.bytes().all(|byte|byte.is_ascii_alphanumeric()||byte==b'-'))
 };
 if !valid_host{return Err(NodeError::InvalidHost);}Ok(())
}

/// Identity of one runtime incarnation, not a hash of its reusable name.
///
/// Production startup should use `fresh`. Explicit identities are useful
/// for development or a separately enforced durable incarnation scheme.
/// Reusing name/id/incarnation for a restarted runtime can alias old Actors.
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct NodeIdentity{pub name:NodeName,pub id:NodeId,pub incarnation:u64}
impl NodeIdentity{
 pub fn new(name:NodeName,id:NodeId,incarnation:u64)->Result<Self,NodeError>{
  let identity=Self{name,id,incarnation};identity.validate()?;Ok(identity)
 }
 /// Generate a new NodeId and a nonzero incarnation using OS entropy.
 /// The identifier is intentionally fresh even when a node name is reused:
 /// existing Actor frames carry NodeId and must not alias a restarted VM.
 pub fn fresh(name:NodeName)->Result<Self,NodeError>{
  name.validate()?;
  let mut id=[0u8;16];getrandom::fill(&mut id).map_err(|_|NodeError::Entropy)?;
  for _ in 0..8{
   let mut bytes=[0u8;8];getrandom::fill(&mut bytes).map_err(|_|NodeError::Entropy)?;
   let incarnation=u64::from_le_bytes(bytes);
   if incarnation!=0{return Self::new(name,NodeId(id),incarnation);}
  }
  Err(NodeError::Entropy)
 }
 pub fn validate(&self)->Result<(),NodeError>{
  self.name.validate()?;
  if self.incarnation==0{return Err(NodeError::ZeroIncarnation);}Ok(())
 }
}

/// Membership-list and connection-propagation policy, not authentication.
#[derive(Debug,Clone,Copy,PartialEq,Eq,Hash)]
#[repr(u8)]
pub enum NodeVisibility{Visible=0,Hidden=1}
impl NodeVisibility{
 /// A connection is hidden when either endpoint requests hidden mode.
 pub fn negotiated_with(self,peer:Self)->Self{
  match (self,peer){(Self::Visible,Self::Visible)=>Self::Visible,_=>Self::Hidden}
 }
 pub fn in_default_node_list(self)->bool{self==Self::Visible}
}
impl TryFrom<u8> for NodeVisibility{
 type Error=NodeError;
 fn try_from(value:u8)->Result<Self,Self::Error>{
  match value{0=>Ok(Self::Visible),1=>Ok(Self::Hidden),_=>Err(NodeError::InvalidVisibility)}
 }
}
impl From<NodeVisibility> for u8{
 fn from(value:NodeVisibility)->Self{match value{NodeVisibility::Visible=>0,NodeVisibility::Hidden=>1}}
}

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct NodeConfig{
 pub identity:NodeIdentity,
 pub visibility:NodeVisibility,
 /// Opt-in visible-node connection propagation. UCell defaults to explicit
 /// connections; hidden endpoints always suppress propagation.
 pub connect_all:bool,
}
impl NodeConfig{
 pub fn new(identity:NodeIdentity)->Result<Self,NodeError>{
  identity.validate()?;Ok(Self{identity,visibility:NodeVisibility::Visible,connect_all:false})
 }
 pub fn validate(&self)->Result<(),NodeError>{self.identity.validate()}
 pub fn connection_visibility(&self,peer:NodeVisibility)->NodeVisibility{self.visibility.negotiated_with(peer)}
 pub fn allows_transitive_connections(&self,peer:NodeVisibility)->bool{
  self.connect_all&&self.connection_visibility(peer)==NodeVisibility::Visible
 }
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum ConnectionState{Disconnected,Connecting,Connected,Disconnecting,Failed}
/// These describe the locally observed connection, never proven Actor death.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum DownReason{
 ExplicitDisconnect,TransportLost,HeartbeatTimeout,ProtocolError,
 AuthenticationFailed,IdentityMismatch,Shutdown,
}
#[derive(Debug,Clone,PartialEq,Eq)]
pub enum NodeEvent{
 NodeUp{peer:NodeIdentity,visibility:NodeVisibility,connection_id:u64},
 NodeDown{peer:NodeIdentity,visibility:NodeVisibility,connection_id:u64,reason:DownReason},
 ConnectionFailed{peer:NodeIdentity,visibility:NodeVisibility,connection_id:u64,reason:DownReason},
}

// Session identifiers are unique across connection models in this process.
// They are not wire identities, authentication tokens or durable epochs.
static LAST_CONNECTION_ID:AtomicU64=AtomicU64::new(0);

/// Pure local state for one expected peer. It never opens or closes a socket.
///
/// A driver must publish NodeUp before admitting that session's messages and
/// publish its closing event after draining/discarding that session's input.
/// Retrying requires an explicit begin_connect, including after disconnect.
#[derive(Debug)]
pub struct NodeConnection{
 peer:NodeIdentity,visibility:NodeVisibility,configured_visibility:NodeVisibility,state:ConnectionState,
 connection_id:u64,announced:bool,requested_reason:Option<DownReason>,last_reason:Option<DownReason>,
}
impl NodeConnection{
 /// Visibility is the effective result of both endpoint configurations.
 pub fn new(peer:NodeIdentity,visibility:NodeVisibility)->Result<Self,NodeError>{
  peer.validate()?;
  Ok(Self{peer,visibility,configured_visibility:visibility,state:ConnectionState::Disconnected,connection_id:0,
   announced:false,requested_reason:None,last_reason:None})
 }
 pub fn peer(&self)->&NodeIdentity{&self.peer}
 pub fn visibility(&self)->NodeVisibility{self.visibility}
 pub fn state(&self)->ConnectionState{self.state}
 pub fn connection_id(&self)->u64{self.connection_id}
 pub fn last_reason(&self)->Option<DownReason>{self.last_reason}
 pub fn is_connected(&self)->bool{
  self.announced&&matches!(self.state,ConnectionState::Connected|ConnectionState::Disconnecting)
 }
 pub fn in_default_node_list(&self)->bool{self.is_connected()&&self.visibility.in_default_node_list()}
 pub fn begin_connect(&mut self)->Result<u64,NodeError>{
  if !matches!(self.state,ConnectionState::Disconnected|ConnectionState::Failed){return Err(NodeError::InvalidTransition);}
  let previous=LAST_CONNECTION_ID.fetch_update(Ordering::Relaxed,Ordering::Relaxed,|value|value.checked_add(1))
   .map_err(|_|NodeError::ConnectionCounterExhausted)?;
  self.connection_id=previous+1;self.state=ConnectionState::Connecting;
  self.visibility=self.configured_visibility;
  self.announced=false;self.requested_reason=None;self.last_reason=None;Ok(self.connection_id)
 }
 /// Merge the peer's negotiated visibility before announcing this session.
 /// A reconnect starts again from the configured local visibility.
 pub fn negotiate_visibility(&mut self,connection_id:u64,peer:NodeVisibility)->Result<(),NodeError>{
  self.check_session(connection_id)?;
  if self.state!=ConnectionState::Connecting{return Err(NodeError::InvalidTransition);}
  self.visibility=self.visibility.negotiated_with(peer);Ok(())
 }
 /// Called after transport authentication and exact expected-peer checks.
 pub fn complete_connect(&mut self,connection_id:u64,actual_peer:&NodeIdentity)->Result<NodeEvent,NodeError>{
  self.check_session(connection_id)?;
  if self.state!=ConnectionState::Connecting{return Err(NodeError::InvalidTransition);}
  actual_peer.validate()?;
  if actual_peer!=&self.peer{return Err(NodeError::PeerMismatch);}
  self.state=ConnectionState::Connected;self.announced=true;
  Ok(NodeEvent::NodeUp{peer:self.peer.clone(),visibility:self.visibility,connection_id})
 }
 /// Return the session the driver must close. This does not emit NodeDown
 /// or claim that the remote runtime/Actors stopped. Repeated requests are
 /// idempotent; a connecting session cannot subsequently become connected.
 pub fn request_disconnect(&mut self)->Option<u64>{
  match self.state{
   ConnectionState::Connecting|ConnectionState::Connected=>{
    self.state=ConnectionState::Disconnecting;self.requested_reason=Some(DownReason::ExplicitDisconnect);Some(self.connection_id)
   }
   ConnectionState::Disconnecting=>Some(self.connection_id),
   ConnectionState::Disconnected|ConnectionState::Failed=>None,
  }
 }
 /// Confirm one session closed. The first call emits exactly one local
 /// closing event; duplicates are ignored, stale sessions cannot close a
 /// replacement, and setup failures do not fabricate a NodeDown event.
 pub fn transport_closed(&mut self,connection_id:u64,reason:DownReason)->Result<Option<NodeEvent>,NodeError>{
  self.check_session(connection_id)?;
  if matches!(self.state,ConnectionState::Disconnected|ConnectionState::Failed){return Ok(None);}
  let reason=self.requested_reason.take().unwrap_or(reason);
  let established=self.announced;
  self.announced=false;self.last_reason=Some(reason);
  self.state=if !established&&!matches!(reason,DownReason::ExplicitDisconnect|DownReason::Shutdown){
   ConnectionState::Failed
  }else{ConnectionState::Disconnected};
  let event=if established{
   NodeEvent::NodeDown{peer:self.peer.clone(),visibility:self.visibility,connection_id,reason}
  }else{
   NodeEvent::ConnectionFailed{peer:self.peer.clone(),visibility:self.visibility,connection_id,reason}
  };
  Ok(Some(event))
 }
 fn check_session(&self,connection_id:u64)->Result<(),NodeError>{
  if connection_id==0||connection_id!=self.connection_id{return Err(NodeError::StaleConnection);}Ok(())
 }
}

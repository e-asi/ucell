//! One preverified deployment participant, driven by its owning host loop.
use crate::{resident::{CohortMember,PublicationCohort,PublicationGroup},Diagnostic};
use ucell_distributed::{node::NodeIdentity,rpc::{self,Incoming,IncomingKind},release::{Action,Command,Phase,Reply}};
use ucell_nested_vm::scheduled_actor::ReleasePhase;
use ucell_distributed::release::Reference;
use std::time::{Duration,Instant};
pub struct ReleaseAgent{scope:String,node:rpc::Handle,coordinator:NodeIdentity,members:Option<Vec<CohortMember>>,cohort:Option<PublicationCohort>,transaction:Option<Reference>,release:[u8;32],phase:Phase,preparing:bool,commit_decided:bool,detail:String}
impl ReleaseAgent{
 pub fn admit_continuation(&self,incoming:&Incoming)->crate::Result<crate::resident::RemoteContinuation>{self.cohort.as_ref().ok_or_else(||vec![Diagnostic::new("publish","E_CAUSAL_ADMISSION","release drain has not started")])?.admit_continuation(incoming)}
 pub fn new(scope:String,node:rpc::Handle,coordinator:NodeIdentity,members:Vec<CohortMember>)->std::result::Result<Self,(Vec<Diagnostic>,Vec<CohortMember>)>{
  let invalid=scope.is_empty()||scope.len()>128||members.is_empty()||members.len()>16;
  if invalid{return Err((vec![Diagnostic::new("publish","E_RELEASE_CONFIG","release participant requires a scope and 1..16 verified groups")],members));}
  let release=members[0].candidate.release_id();
  if members.iter().any(|member|member.candidate.release_id()!=release){return Err((vec![Diagnostic::new("publish","E_RELEASE_ID","all local members must belong to the same signed release")],members));}
  Ok(Self{scope,node,coordinator,members:Some(members),cohort:None,transaction:None,release,phase:Phase::Draining,preparing:false,commit_decided:false,detail:String::new()})
 }
 pub fn phase(&self)->Phase{self.phase}
 pub fn status(&self)->Option<Reply>{self.transaction.map(|transaction|self.reply(&Command{transaction,release:self.release,action:Action::Status,drain_ms:0}))}
 pub fn poll(&mut self){
  if !matches!(self.phase,Phase::Draining|Phase::Drained){return;}
  if !self.preparing{if let Some(cohort)=&mut self.cohort{match cohort.poll_drained(){Ok(true)=>self.phase=Phase::Drained,Ok(false)=>self.phase=Phase::Draining,Err(_)=>{self.phase=Phase::Failed;self.detail="drain or state preparation failed".into();}}}return;}
  if let Some(cohort)=&mut self.cohort{match cohort.poll_prepare(){ReleasePhase::Prepared=>self.phase=Phase::Prepared,ReleasePhase::Failed(_)=>{self.phase=Phase::Failed;self.detail="drain or state preparation failed".into();},ReleasePhase::Aborted=>self.phase=Phase::Aborted,_=>{}}}
 }
 pub fn handle(&mut self,incoming:&Incoming)->std::result::Result<Reply,&'static str>{
  let IncomingKind::Release{scope,command}=&incoming.operation else{return Err("not a release control request")};
  if !incoming.release_authorized(){return Err("release coordinator authorization revoked");}
  let origin=incoming.origin_identity().ok_or("release control session is closed")?;
  if origin.id!=self.coordinator.id||origin.incarnation!=self.coordinator.incarnation||origin.name!=self.coordinator.name{return Err("release coordinator incarnation mismatch");}
  if *scope!=self.scope||command.release!=self.release||incoming.binding.address.owner!=self.node.local().id||incoming.binding.address.owner_epoch!=self.node.local().incarnation{return Err("release scope/content/participant mismatch");}
  if Instant::now()>=incoming.deadline{return Err("release control request expired");}
  if let Some(transaction)=self.transaction{if transaction!=command.transaction{return Err("another release transaction owns this participant");}}
  else{if !matches!(command.action,Action::Drain|Action::Prepare|Action::Abort){return Err("release transaction was not prepared");}self.transaction=Some(command.transaction);}
  match command.action{
   Action::Drain|Action::Prepare=>{
    if command.action==Action::Prepare{self.preparing=true;}
    if self.cohort.is_none()&&matches!(self.phase,Phase::Draining|Phase::Drained){
     let members=self.members.take().ok_or("release members are unavailable")?;
     match PublicationCohort::queue(members,Some(self.node.clone()),Duration::from_millis(command.drain_ms as u64)){
      Ok(cohort)=>self.cohort=Some(cohort),Err((_,members))=>{self.members=Some(members);self.phase=Phase::Failed;self.detail="verified cohort could not be queued".into();},
     }
    }self.poll();
   },
   Action::Status=>self.poll(),
   Action::Commit=>{
    if matches!(self.phase,Phase::Committed|Phase::Released){}else{
     if !matches!(self.phase,Phase::Prepared|Phase::InDoubt){return Err("release is not prepared");}
     self.commit_decided=true;
     match self.cohort.as_mut().ok_or("release cohort missing")?.commit(){Ok(())=>{self.phase=Phase::Committed;self.detail.clear();},Err(_)=>{self.phase=Phase::InDoubt;self.detail="commit requires reconciliation; admission remains fenced".into();}}
    }
   },
   Action::Release=>{
    if self.phase!=Phase::Released{if self.phase!=Phase::Committed{return Err("release has not committed");}self.cohort.as_mut().unwrap().release().map_err(|_|"release fence changed")?;self.phase=Phase::Released;}
   },
   Action::Abort=>{
    if self.commit_decided{return Err("commit decision cannot be aborted");}
    if let Some(cohort)=&mut self.cohort{cohort.abort().map_err(|_|"committed cohort cannot abort")?;}self.phase=Phase::Aborted;
   },
  }
  Ok(self.reply(command))
 }
 fn reply(&self,command:&Command)->Reply{Reply{transaction:command.transaction,release:self.release,phase:self.phase,actors:self.cohort.as_ref().map_or(0,|cohort|cohort.reports().iter().map(|report|report.actors as u32).sum()),detail:self.detail.clone()}}
 #[expect(clippy::result_large_err)] // Return the unchanged coordinator with its owned groups until it can finish.
 pub fn into_groups(mut self)->std::result::Result<Vec<(String,PublicationGroup)>,Self>{
  if let Some(cohort)=self.cohort.take(){match cohort.into_groups(){Ok(groups)=>Ok(groups),Err(cohort)=>{self.cohort=Some(cohort);Err(self)}}}
  else{Ok(self.members.take().unwrap_or_default().into_iter().map(|member|(member.name,member.group)).collect())}
 }
}

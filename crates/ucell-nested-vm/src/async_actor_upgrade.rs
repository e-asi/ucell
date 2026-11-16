//! Additive cutover after the current turn, retaining its original executable
//! and wait ticket. No frame is reinterpreted or business request replayed.
use super::*;

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum UpgradeStatus{Pending,Applied{revision:u64},Failed(Fault)}
#[derive(Clone,Debug)]
pub struct Upgrade{version:u64,schema:u32,state:Arc<Mutex<UpgradeStatus>>}
impl Upgrade{
 pub fn version(&self)->u64{self.version}
 pub fn schema_version(&self)->u32{self.schema}
 pub fn status(&self)->UpgradeStatus{crate::lock(&self.state).clone()}
}
pub(super) struct Queued{plan:Arc<Plan>,image:Arc<CodeImage>,receipt:Upgrade}
pub(crate) struct Replacement{pub bytes:usize,pub revision:u64,plan:Arc<Plan>,image:Arc<CodeImage>,store:ActorStore}
impl Actor{
 pub(crate) fn prepare_replacement(&self,next:Arc<Plan>,image:Arc<CodeImage>)->Result<Replacement,Fault>{
  if self.pending()!=0||self.queued_upgrade.is_some(){return Err(invalid("group upgrade requires empty, idle Actor mailboxes"));}
  self.validate_upgrade(&next,&image)?;
  let(store,bytes,revision)=self.store.fork_upgrade(&self.plan.contract,&next.contract,Arc::clone(&image))?;
  Ok(Replacement{plan:next,image,store,bytes,revision})
 }
 pub(crate) fn swap_replacement(&mut self,mut prepared:Replacement)->Replacement{
  std::mem::swap(&mut self.plan,&mut prepared.plan);std::mem::swap(&mut self.image,&mut prepared.image);std::mem::swap(&mut self.store,&mut prepared.store);prepared
 }
 fn validate_upgrade(&self,next:&Plan,image:&CodeImage)->Result<(),Fault>{
  if self.closed||self.admission_closed{return Err(Fault::Cancelled);}
  if image.state_schema!=next.contract.version||image.version<=self.image.version||image.release_id==self.image.release_id{
   return Err(Fault::InvalidPlan("upgrade requires a newer distinct CodeImage with the target state schema".into()));
  }
  self.plan.contract.require_additive(&next.contract).map_err(|error|Fault::InvalidPlan(error.0))
 }
 fn install_upgrade(&mut self,next:Arc<Plan>,image:Arc<CodeImage>)->Result<u64,Fault>{
  let(revision,_)=self.store.upgrade_contracts(&self.plan.contract,&next.contract,Arc::clone(&image))?;
  self.plan=next;self.image=image;Ok(revision)
 }
 /// Caller must authenticate the image and its plan before admission. Only
 /// one candidate is retained. Existing messages keep their order and bind
 /// to the new executable after the current turn commits or is cancelled.
 /// Dropping the receipt does not cancel an admitted upgrade.
 pub fn request_upgrade(&mut self,next:Arc<Plan>,image:Arc<CodeImage>)->Result<Upgrade,Fault>{
  if self.queued_upgrade.is_some(){return Err(invalid("an async Actor upgrade is already pending"));}
  self.validate_upgrade(&next,&image)?;
  let receipt=Upgrade{version:image.version,schema:image.state_schema,state:Arc::new(Mutex::new(UpgradeStatus::Pending))};
  self.queued_upgrade=Some(Queued{plan:next,image,receipt:receipt.clone()});
  self.apply_pending_upgrade();Ok(receipt)
 }
 pub fn cancel_upgrade(&mut self,receipt:&Upgrade)->bool{
  if !self.queued_upgrade.as_ref().is_some_and(|pending|Arc::ptr_eq(&pending.receipt.state,&receipt.state)){return false;}
  self.discard_pending_upgrade();true
 }
 pub(super) fn discard_pending_upgrade(&mut self){
  if let Some(pending)=self.queued_upgrade.take(){*crate::lock(&pending.receipt.state)=UpgradeStatus::Failed(Fault::Cancelled);}
 }
 pub(crate) fn apply_pending_upgrade(&mut self){
  if self.closed||self.admission_closed{self.discard_pending_upgrade();return;}
  if self.current.is_some(){return;}
  let Some(pending)=self.queued_upgrade.take() else{return;};
  let result=self.install_upgrade(pending.plan,pending.image);
  *crate::lock(&pending.receipt.state)=match result{Ok(revision)=>UpgradeStatus::Applied{revision},Err(fault)=>UpgradeStatus::Failed(fault)};
 }
 /// Immediate variant for hosts that already stopped the current turn.
 pub fn upgrade_when_idle(&mut self,next:Arc<Plan>,image:Arc<CodeImage>)->Result<u64,Fault>{
  if self.current.is_some()||self.queued_upgrade.is_some(){return Err(invalid("async Actor must be idle without a pending upgrade"));}
  self.validate_upgrade(&next,&image)?;self.install_upgrade(next,image)
 }
}

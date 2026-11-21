//! Nonblocking, mailbox-serialized state commit after a native
//! LLVM Async Actor continuation completes.
//!
//! Immutable Actor snapshot execution and Actor state mutation are
//! deliberately separate: a successful continuation RESULT must
//! explicitly produce a new candidate value under a trusted Host
//! mapper. Only the original StateTicket can authorize its commit.
//! Mailbox full is retried without re-running the native await/effect.
use std::panic::{catch_unwind,AssertUnwindSafe};
use std::sync::Arc;
use ucell_app::{AsyncCommitLease,CallError,CommitReceipt,GuestError,StateTicket,VersionedActorRef};
use ucell_async_host::{AsyncSession,HostError};
use ucell_schema::{decode,Error as SchemaError,Value,Schema,AsyncStatePatchPlan};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum CommitProgress{
    /// The original signed CodeImage continuation is still executing.
    Running,
    /// Continuation finished; original state candidate retained while
    /// the Actor mailbox is at capacity. Poll again from a Host worker.
    Backpressured,
    /// Mailbox accepted the CAS; wait for Actor serialization.
    AwaitingMailbox,
    /// The Actor acknowledged an exactly-once successful CAS.
    Committed(u64),
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum AsyncCommitError{
    Native(HostError),
    Decode(SchemaError),
    Mapper(GuestError),
    MapperPanicked,
    Mailbox(CallError),
    Failed,
}
enum Phase{
    Running(AsyncSession),
    /// The candidate is retained after the final native result has
    /// been consumed; native effects MUST NOT be repeated on retries.
    Admission(Value),
    /// A successful Actor queue send transfers ownership of candidate
    /// state into one Commit envelope, guarded by a receipt.
    Awaiting(CommitReceipt),
    Committed(u64),
    Failed,
}
/// Owner of one native Async Actor completion and an optimistic Actor
/// state commit. NOT a future that autonomously runs in background.
/// Host pollers call poll_with() in short nonblocking turns.
///
/// A mapper returns a COMPLETE canonical candidate Actor state, not
/// a patch to live memory. It runs outside the Actor mailbox; only
/// the final CAS is serialized by the Actor. The mapper may be invoked
/// once, after native completion; never on mailbox-full retries.
///
/// Important: callback must be trusted Host Rust logic, not an
/// unpinned function pointer into a mutable native CodeImage.
pub struct AsyncCommitSession{
    actor:VersionedActorRef,
    ticket:StateTicket,
    handler_id:u32,
    phase:Phase,
    lease:Option<Arc<AsyncCommitLease>>,
}
impl AsyncCommitSession{
    pub(crate) fn new(
        actor:VersionedActorRef,ticket:StateTicket,session:AsyncSession,
        handler_id:u32,lease:AsyncCommitLease,
    )->Self{
        Self{actor,ticket,handler_id,phase:Phase::Running(session),lease:Some(Arc::new(lease))}
    }
    pub fn ticket(&self)->&StateTicket{&self.ticket}
    pub(crate) fn needs_mapper(&self)->bool{matches!(self.phase,Phase::Running(_))}
    pub fn handler_id(&self)->u32{self.handler_id}
    pub fn cancel(&self)->Result<(),AsyncCommitError>{
        match &self.phase{
            Phase::Running(session)=>session.cancel().map_err(AsyncCommitError::Native),
            Phase::Admission(_)|Phase::Awaiting(_)|Phase::Committed(_)=>{
                // Too late to cancel a state commit that was admitted
                // to the Actor mailbox. Cancellation is NOT a rollback.
                Err(AsyncCommitError::Failed)
            }
            Phase::Failed=>Err(AsyncCommitError::Failed),
        }
    }
    fn attempt_admission(&mut self,candidate:Value)
    ->Result<CommitProgress,AsyncCommitError>{
        // submit_ticket currently consumes its candidate on failure,
        // so preserve the original on a MailboxFull retry. No effects
        // or mapper callback are reexecuted during subsequent polls.
        match self.actor.submit_ticket_with_lease(self.ticket.clone(),candidate.clone(),self.lease.clone()){
            Ok(receipt)=>{
                self.lease.take();
                self.phase=Phase::Awaiting(receipt);
                Ok(CommitProgress::AwaitingMailbox)
            }
            Err(CallError::Full)=>{
                self.phase=Phase::Admission(candidate);
                Ok(CommitProgress::Backpressured)
            }
            Err(error)=>{
                self.phase=Phase::Failed;
                Err(AsyncCommitError::Mailbox(error))
            }
        }
    }
    /// Poll without blocking an Actor scheduler worker or executing
    /// another native await. The Host mapper runs once, on a complete
    /// successful native outcome; its output is validated again under
    /// the Actor's current schema at the mailbox CAS boundary.
    /// Apply an ALREADY VERIFIED signed-release patch plan. A native
    /// continuation's single terminal result becomes one canonical
    /// candidate derived from the original StateTicket snapshot; the
    /// existing mailbox-serialized CAS rejects any intervening message
    /// or hot migration. Do not pass client-controlled/unsigned plans.
    pub fn poll_with_patch(
        &mut self,plan:&AsyncStatePatchPlan,schema:&Schema
    )->Result<CommitProgress,AsyncCommitError>{
        if self.handler_id==0||self.handler_id!=plan.message_id{
            return Err(AsyncCommitError::Mapper(GuestError::StateConflict));
        }
        self.poll_with(|ticket,result|{
            if ticket.actor_type_id!=plan.actor_type_id||
                ticket.schema_version!=plan.schema_version{
                return Err(GuestError::StateConflict);
            }
            plan.candidate(schema,&ticket.snapshot,result)
                .map_err(GuestError::Schema)
        })
    }
    pub fn poll_with<F>(&mut self,mapper:F)
    ->Result<CommitProgress,AsyncCommitError>
    where F:FnOnce(&StateTicket,&Value)->Result<Value,GuestError>{
        let result=self.poll_inner(mapper);
        if result.is_err(){self.lease.take();}
        result
    }
    fn poll_inner<F>(&mut self,mapper:F)->Result<CommitProgress,AsyncCommitError>
    where F:FnOnce(&StateTicket,&Value)->Result<Value,GuestError>{
        let phase=std::mem::replace(&mut self.phase,Phase::Failed);
        match phase{
            Phase::Running(session)=>{
                match session.try_result(){
                    Ok(None)=>{
                        self.phase=Phase::Running(session);
                        Ok(CommitProgress::Running)
                    }
                    Ok(Some(bytes))=>{
                        // Async runtime already sent terminal success.
                        // Drop its port before constructing the Actor CAS.
                        drop(session);
                        let result=decode(&bytes).map_err(AsyncCommitError::Decode)?;
                        let candidate=catch_unwind(AssertUnwindSafe(||
                            mapper(&self.ticket,&result)
                        )).map_err(|_|AsyncCommitError::MapperPanicked)?
                          .map_err(AsyncCommitError::Mapper)?;
                        self.attempt_admission(candidate)
                    }
                    Err(error)=>{
                        drop(session);
                        Err(AsyncCommitError::Native(error))
                    }
                }
            }
            Phase::Admission(candidate)=>self.attempt_admission(candidate),
            Phase::Awaiting(receipt)=>match receipt.try_result(){
                Ok(None)=>{
                    self.phase=Phase::Awaiting(receipt);
                    Ok(CommitProgress::AwaitingMailbox)
                }
                Ok(Some(revision))=>{
                    self.phase=Phase::Committed(revision);
                    Ok(CommitProgress::Committed(revision))
                }
                Err(error)=>Err(AsyncCommitError::Mailbox(error)),
            },
            Phase::Committed(revision)=>{
                self.phase=Phase::Committed(revision);
                Ok(CommitProgress::Committed(revision))
            }
            Phase::Failed=>Err(AsyncCommitError::Failed),
        }
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::Arc;
    use std::time::{Duration,Instant};
    use ucell_app::{spawn,GuestProgram};
    use ucell_code_lifetime::CodeImage;
    use ucell_runtime::Runtime;
    use ucell_schema::{Field,Kind,Schema};

    fn fixture()->(Runtime,VersionedActorRef,StateTicket){
        let runtime=Runtime::new(1,8).unwrap();
        let id=[198u8;32];
        let code=Arc::new(CodeImage::new(198,id,1,()));
        let schema=Schema{type_id:88,version:1,fields:vec![
            Field{id:1,name:"count".into(),kind:Kind::I64,
                default:Some(Value::I64(0))}
        ]};
        let program=Arc::new(GuestProgram::new(code,schema,|_,state,_|{
            let Value::Record(fields)=state else{return Err(GuestError::Rejected)};
            let Some(Value::I64(count))=fields.get_mut(&1) else{
                return Err(GuestError::Rejected);
            };
            *count+=1;
            Ok(Value::Null)
        }).unwrap());
        let actor=spawn(&runtime,8,program,Value::Record(BTreeMap::new())).unwrap();
        let ticket=actor.snapshot_ticket().unwrap();
        (runtime,actor,ticket)
    }
    #[test]
    fn async_commit_rejects_patch_from_another_signed_handler_before_admission(){
        use ucell_schema::{FieldPatch,PatchOp,PatchInput,Field,Kind};
        let (_runtime,actor,ticket)=fixture();
        let schema=Schema{type_id:88,version:1,fields:vec![
            Field{id:1,name:"count".into(),kind:Kind::I64,
                default:Some(Value::I64(0))}
        ]};
        let patch=AsyncStatePatchPlan{
            actor_type_id:88,schema_version:1,message_id:7,
            result_kind:Kind::I64,
            changes:vec![FieldPatch{
                id:1,op:PatchOp::Add,input:PatchInput::AsyncResult
            }],
        };
        let mut pending=AsyncCommitSession{
            actor,ticket,handler_id:3,lease:None,
            phase:Phase::Admission(Value::Record(BTreeMap::from([
                (1,Value::I64(12))
            ])))
        };
        assert!(matches!(
            pending.poll_with_patch(&patch,&schema),
            Err(AsyncCommitError::Mapper(GuestError::StateConflict))
        ));
    }
    #[test]
    fn signed_patch_candidate_commits_with_original_ticket_and_rejects_stale(){
        use ucell_schema::{FieldPatch,PatchOp,PatchInput,Kind,Field};
        let (_runtime,actor,ticket)=fixture();
        let schema=Schema{type_id:88,version:1,fields:vec![
            Field{id:1,name:"count".into(),kind:Kind::I64,
                default:Some(Value::I64(0))}
        ]};
        let patch=AsyncStatePatchPlan{
            actor_type_id:88,schema_version:1,message_id:1,
            result_kind:Kind::I64,changes:vec![
                FieldPatch{id:1,op:PatchOp::Add,input:PatchInput::AsyncResult}
            ]
        };
        let old=ticket.clone();
        let candidate=patch.candidate(&schema,&ticket.snapshot,&Value::I64(11))
            .unwrap();
        let first=actor.commit_ticket(ticket,candidate,
            Duration::from_secs(2)).unwrap();
        assert_eq!(first,old.revision+1);
        let reused=patch.candidate(&schema,&old.snapshot,&Value::I64(200))
            .unwrap();
        assert!(matches!(actor.commit_ticket(old,reused,
            Duration::from_secs(2)),
            Err(CallError::Guest(GuestError::StateConflict))));
        assert_eq!(decode(&actor.snapshot().unwrap()).unwrap(),
            Value::Record(BTreeMap::from([(1,Value::I64(11))])));
    }
    #[test]
    fn committed_state_can_only_arrive_through_original_ticket_mailbox_cas(){
        let (_runtime,actor,ticket)=fixture();
        // This fixture creates an already-completed native outcome
        // without fabricating a native DLL. Only the mailbox half is
        // exercised here; the integration path uses AsyncSession.
        let mut session=AsyncCommitSession{
            actor:actor.clone(),ticket:ticket.clone(),handler_id:1,lease:None,
            phase:Phase::Admission(Value::Record(BTreeMap::from([
                (1,Value::I64(42))
            ]))),
        };
        assert_eq!(session.poll_with(|_,_|unreachable!()).unwrap(),
                   CommitProgress::AwaitingMailbox);
        let until=Instant::now()+Duration::from_secs(2);
        loop{
            match session.poll_with(|_,_|unreachable!()){
                Ok(CommitProgress::Committed(revision))=>{
                    assert_eq!(revision,ticket.revision+1);
                    break;
                }
                Ok(CommitProgress::AwaitingMailbox)=>{
                    assert!(Instant::now()<until);
                    std::thread::yield_now();
                }
                other=>panic!("unexpected commit receipt: {other:?}"),
            }
        }
        assert_eq!(session.poll_with(|_,_|unreachable!()).unwrap(),
                   CommitProgress::Committed(ticket.revision+1));
    }
    #[test]
    fn stale_async_state_cannot_overwrite_newer_actor_mailbox_turn(){
        let (_runtime,actor,ticket)=fixture();
        actor.send(Value::Null).unwrap();
        let until=Instant::now()+Duration::from_secs(2);
        while actor.snapshot_ticket().unwrap().revision==ticket.revision{
            assert!(Instant::now()<until);
            std::thread::yield_now();
        }
        let mut session=AsyncCommitSession{
            actor:actor.clone(),ticket,handler_id:1,lease:None,
            phase:Phase::Admission(Value::Record(BTreeMap::from([
                (1,Value::I64(999))
            ]))),
        };
        assert_eq!(session.poll_with(|_,_|unreachable!()).unwrap(),
                   CommitProgress::AwaitingMailbox);
        let until=Instant::now()+Duration::from_secs(2);
        loop{
            match session.poll_with(|_,_|unreachable!()){
                Err(AsyncCommitError::Mailbox(CallError::Guest(
                    GuestError::StateConflict)))=>break,
                Ok(CommitProgress::AwaitingMailbox)=>{
                    assert!(Instant::now()<until);
                    std::thread::yield_now();
                }
                other=>panic!("expected stale ticket conflict: {other:?}"),
            }
        }
        let actual=decode(&actor.snapshot().unwrap()).unwrap();
        assert_eq!(actual,Value::Record(BTreeMap::from([
            (1,Value::I64(1))
        ])));
    }
}

//! Bounded in-process custody of already-computed RPC replies.
//! Nothing in this queue re-executes providers or durably journals bytes.
use std::collections::VecDeque;
use std::sync::{Mutex,MutexGuard};
use std::time::{Duration,Instant};
use crate::async_effect_executor::CompletedEffectReply;
use crate::wait_registry::{WaitError,Wake};

fn lock<T>(mutex:&Mutex<T>)->MutexGuard<'_,T>{
    mutex.lock().unwrap_or_else(|poison|poison.into_inner())
}
struct Entry{at:Instant,reply:CompletedEffectReply}
struct State{entries:VecDeque<Entry>,bytes:usize}
/// Reject oversize/over-capacity replies *with original ownership intact*.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum StoreError{Full,TooLarge}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct QueueStats{pub entries:usize,pub bytes:usize,pub capacity:usize,pub byte_budget:usize}

/// A bounded, thread-safe holding area while the Host reconciles or
/// retries completion admission. Entries must be drained explicitly before
/// dropping this object if completed effects require durable recovery.
pub struct RetainedReplyQueue{
    capacity:usize,byte_budget:usize,
    state:Mutex<State>,
}
impl RetainedReplyQueue{
    pub fn new(capacity:usize,byte_budget:usize)->Result<Self,&'static str>{
        if capacity==0||byte_budget==0{return Err("retained reply limits must be positive");}
        Ok(Self{capacity,byte_budget,state:Mutex::new(State{
            entries:VecDeque::new(),bytes:0,
        })})
    }
    pub fn stats(&self)->QueueStats{
        let state=lock(&self.state);
        QueueStats{entries:state.entries.len(),bytes:state.bytes,
            capacity:self.capacity,byte_budget:self.byte_budget}
    }
    /// Atomically reserve byte and item capacity. No eviction or copying.
    /// A caller that receives Err MUST retain or journal the same receipt.
    pub fn try_store(&self,reply:CompletedEffectReply)
        ->Result<(),(StoreError,CompletedEffectReply)>{
        let mut state=lock(&self.state);
        let len=reply.bytes().len();
        if len>self.byte_budget{return Err((StoreError::TooLarge,reply));}
        let Some(total)=state.bytes.checked_add(len) else{
            return Err((StoreError::Full,reply));
        };
        if state.entries.len()>=self.capacity||total>self.byte_budget{
            return Err((StoreError::Full,reply));
        }
        state.entries.push_back(Entry{at:Instant::now(),reply});
        state.bytes=total;
        Ok(())
    }
    /// Transfer the oldest completed reply to the caller; locks are released
    /// before any external delivery or destructor. Ownership is never lost.
    pub fn take_oldest(&self)->Option<CompletedEffectReply>{
        let mut state=lock(&self.state);
        let entry=state.entries.pop_front()?;
        state.bytes-=entry.reply.bytes().len();
        Some(entry.reply)
    }
    /// One bounded retry attempt without holding the queue mutex across
    /// WaitRegistry locks or scheduler callbacks. Failed delivery returns
    /// the receipt; caller decides whether to requeue or reconcile.
    pub fn try_deliver_oldest(&self)
        ->Option<Result<Wake,(WaitError,CompletedEffectReply)>>{
        self.take_oldest().map(CompletedEffectReply::try_deliver)
    }
    /// Explicitly hand stale replies to a supervisor/journal. Time-based
    /// pruning must NEVER silently discard an already-executed effect.
    /// This removes at most `limit` oldest receipts.
    pub fn take_older_than(&self,now:Instant,age:Duration,limit:usize)
        ->Vec<CompletedEffectReply>{
        let mut state=lock(&self.state);
        let mut taken=Vec::new();
        while taken.len()<limit{
            let Some(front)=state.entries.front() else{break;};
            if now.saturating_duration_since(front.at)<age{break;}
            let entry=state.entries.pop_front().expect("verified front");
            state.bytes-=entry.reply.bytes().len();
            taken.push(entry.reply);
        }
        taken
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use std::sync::Arc;
    use std::time::Instant;
    use ucell_code_lifetime::CodeImage;
    use ucell_scheduler::{Runnable,Scheduler};
    use crate::wait_registry::{WaitRegistry,WaitSource};

    struct Idle;
    impl Runnable for Idle{fn run(&self,_budget:usize)->bool{false}}
    fn receipt(registry:&Arc<WaitRegistry>,id:u128,bytes:Vec<u8>)
        ->CompletedEffectReply{
        let runnable:Arc<dyn Runnable>=Arc::new(Idle);
        let ticket=registry.register(WaitSource::Rpc(id),
            Arc::new(CodeImage::new(1,[1;32],1,())),
            runnable,None).unwrap();
        CompletedEffectReply::new(Arc::clone(registry),ticket,id,bytes)
    }

    #[test]
    fn bounded_custody_returns_original_rejected_reply_and_tracks_bytes(){
        let mut scheduler=Scheduler::new(1,2);
        let waits=Arc::new(WaitRegistry::new(scheduler.handle(),4).unwrap());
        let queue=RetainedReplyQueue::new(2,5).unwrap();
        queue.try_store(receipt(&waits,1,vec![1,2,3])).unwrap_or_else(|_|panic!());
        queue.try_store(receipt(&waits,2,vec![4,5])).unwrap_or_else(|_|panic!());
        assert_eq!(queue.stats().bytes,5);
        let (error,rejected)=match queue.try_store(receipt(&waits,3,vec![9])){
            Err(error)=>error,Ok(())=>panic!("queue must reject third reply"),
        };
        assert_eq!(error,StoreError::Full);
        assert_eq!(rejected.bytes(),&[9]);
        let (_,too_large)=match queue.try_store(receipt(&waits,4,vec![7;6])){
            Err(error)=>error,Ok(())=>panic!("oversize reply admitted"),
        };
        assert_eq!(too_large.bytes().len(),6);
        assert_eq!(queue.take_oldest().unwrap().into_parts().2,vec![1,2,3]);
        assert_eq!(queue.stats().bytes,2);
        assert_eq!(queue.take_oldest().unwrap().into_parts().2,vec![4,5]);
        assert_eq!(queue.stats().entries,0);
        scheduler.shutdown();
    }

    #[test]
    fn completed_reply_is_delivered_once_without_reexecuting_provider(){
        let mut scheduler=Scheduler::new(1,2);
        let waits=Arc::new(WaitRegistry::new(scheduler.handle(),2).unwrap());
        let queue=RetainedReplyQueue::new(2,1024).unwrap();
        queue.try_store(receipt(&waits,55,vec![8,9])).unwrap_or_else(|_|panic!());
        assert!(matches!(queue.try_deliver_oldest(),Some(Ok(Wake::Scheduled))));
        assert_eq!(queue.stats().entries,0);
        scheduler.shutdown();
    }

    #[test]
    fn reply_can_be_admitted_after_earlier_ready_bytes_are_consumed(){
        let mut scheduler=Scheduler::new(1,2);
        let waits=Arc::new(WaitRegistry::with_reply_budget(
            scheduler.handle(),2,3).unwrap());
        let queue=RetainedReplyQueue::new(2,10).unwrap();
        let first=receipt(&waits,100,vec![1,2,3]);
        let first_ticket=first.ticket();
        let second=receipt(&waits,101,vec![4,5]);
        let second_ticket=second.ticket();
        assert_eq!(first.try_deliver().ok(),Some(Wake::Scheduled));
        let (error,second)=match second.try_deliver(){
            Err(failure)=>failure,Ok(_)=>panic!("second reply must be backpressured"),
        };
        assert_eq!(error,WaitError::BufferFull);
        queue.try_store(second).unwrap_or_else(|_|panic!());
        assert_eq!(queue.stats().bytes,2);
        assert!(matches!(waits.take_ready(first_ticket),
            Some(delivery) if delivery.event==crate::wait_registry::WaitEvent::Rpc(vec![1,2,3])));
        assert_eq!(queue.try_deliver_oldest().and_then(Result::ok),
            Some(Wake::Scheduled));
        assert!(matches!(waits.take_ready(second_ticket),
            Some(delivery) if delivery.event==crate::wait_registry::WaitEvent::Rpc(vec![4,5])));
        assert_eq!(queue.stats().entries,0);
        assert_eq!(waits.stats().reply_bytes,0);
        scheduler.shutdown();
    }

    #[test]
    fn explicit_stale_drain_never_disposes_reply_implicitly(){
        let mut scheduler=Scheduler::new(1,2);
        let waits=Arc::new(WaitRegistry::new(scheduler.handle(),2).unwrap());
        let queue=RetainedReplyQueue::new(2,100).unwrap();
        queue.try_store(receipt(&waits,9,vec![9;10])).unwrap_or_else(|_|panic!());
        let stale=queue.take_older_than(Instant::now(),Duration::ZERO,1);
        assert_eq!(stale.len(),1);
        assert_eq!(stale[0].bytes(),&[9;10]);
        assert_eq!(queue.stats().bytes,0);
        scheduler.shutdown();
    }
}

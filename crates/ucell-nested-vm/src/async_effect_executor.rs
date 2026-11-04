//! Adapter from a claimed source-level `.cer await` effect into the bounded
//! Host worker pool. Blocking provider calls never run on Actor workers.
//! This is a transient process-local path, not a durable effect journal.
use std::panic::{catch_unwind,AssertUnwindSafe,resume_unwind};
use std::sync::Arc;
use ucell_async_vm::AwaitRequest;
use ucell_effects_executor::{EffectHandle,SubmitError};
use crate::async_wake::PendingEffect;
use crate::wait_registry::{WaitError,WaitRegistry,Wake};

/// A queued request still belongs to the host but has not entered a
/// transport. If the bounded queue rejects it (or a queued closure is
/// discarded), Drop wins the pre-submission cancel transition.
struct QueuedIntent {
    registry:Arc<WaitRegistry>,
    effect:Option<PendingEffect>,
}
impl Drop for QueuedIntent {
    fn drop(&mut self){
        if let Some(effect)=self.effect.take(){
            let _=effect.cancel_before_submission(&self.registry);
        }
    }
}

/// Submit one already-claimed source-level request to the bounded blocking
/// executor. The worker checks the final submission gate *after* dequeue,
/// so an expired or cancelled queued request cannot start provider work.
///
/// `execute` must use provider-side idempotency keyed by the correlation ID
/// where the external system supports it. The callback's return bytes must
/// be a canonical `ucell_schema::Value` encoding for the awaiting plan.
///
/// `on_reply` owns the completion-admission result, including rejected
/// reply bytes on backpressure. It MUST arrange reconciliation/retry of the
/// same completed result, not rerun `execute`.
///
/// When the worker panics, the waiting ticket is cancelled before the
/// panic is rethrown to the worker pool's supervision boundary.
/// The caller must not hold an Actor scheduler lock while submitting.
pub fn try_submit_source_effect<F,R>(
    handle:&EffectHandle, registry:Arc<WaitRegistry>, effect:PendingEffect,
    execute:F, on_reply:R
)->Result<(),SubmitError>
where
    F:FnOnce(AwaitRequest)->Vec<u8>+Send+'static,
    R:FnOnce(Result<Wake,(WaitError,Vec<u8>)>)+Send+'static,
{
    let mut queued=QueuedIntent{registry,effect:Some(effect)};
    handle.try_submit(move||{
        let Some(intent)=queued.effect.as_ref() else{return;};
        if !intent.begin_submission(&queued.registry){
            // QueuedIntent::drop only cancels still-Claimed intents.
            return;
        }
        let effect=queued.effect.take().expect("checked effect ownership");
        let outcome=catch_unwind(AssertUnwindSafe(||execute(effect.request)));
        match outcome {
            Ok(bytes)=>{
                let delivered=queued.registry.try_complete_rpc_ticket_owned(
                    effect.ticket,effect.correlation_id,bytes);
                on_reply(delivered);
            }
            Err(panic)=>{
                // A provider error after the gate is an uncertain external
                // outcome: cancel only the local continuation, never retry.
                let _=queued.registry.cancel(effect.ticket);
                resume_unwind(panic);
            }
        }
    })
}

#[cfg(test)]
mod tests{
    use super::*;
    use std::sync::atomic::{AtomicBool,Ordering};
    use std::time::{Duration,Instant};
    use std::thread;
    use ucell_code_lifetime::CodeImage;
    use ucell_effects_executor::EffectExecutor;
    use ucell_scheduler::Scheduler;
    use ucell_schema::{decode,encode,Value};
    use ucellc_parser::{parse,Item};
    use ucellc_continuation::lower;
    use crate::async_wake::{AsyncWakeTask,AsyncOutcome,AsyncWakeError};

    fn task(waits:&Arc<WaitRegistry>,namespace:u64)->Arc<AsyncWakeTask>{
        let ast=parse("async fn query()->i64{let n:i64=await fetch();return n;}")
            .unwrap();
        let Item::Function(function)=&ast.items[0] else{panic!();};
        AsyncWakeTask::new(waits,Arc::new(CodeImage::new(
            21,[21;32],1,()
        )),Arc::new(lower(function).unwrap()),1,vec![],
        namespace,Duration::from_secs(10)).unwrap()
    }
    fn claim(task:&AsyncWakeTask)->PendingEffect{
        let until=Instant::now()+Duration::from_secs(5);
        loop{
            if let Some(effect)=task.take_effect(){return effect;}
            assert!(!task.is_finished());
            assert!(Instant::now()<until);
            thread::yield_now();
        }
    }
    fn finished(task:&AsyncWakeTask)->AsyncOutcome{
        let until=Instant::now()+Duration::from_secs(5);
        loop{
            if task.is_finished(){return task.take_result().unwrap();}
            assert!(Instant::now()<until);
            thread::yield_now();
        }
    }
    #[test]
    fn queued_source_await_runs_on_worker_and_resumes_exact_ticket(){
        let mut scheduler=Scheduler::new(1,2);
        let waits=Arc::new(WaitRegistry::new(scheduler.handle(),2).unwrap());
        let mut pool=EffectExecutor::new(1,2).unwrap();
        let job=task(&waits,470);
        job.start().unwrap();
        let effect=claim(&job);
        let callback=Arc::new(AtomicBool::new(false));
        let called=Arc::clone(&callback);
        try_submit_source_effect(&pool.handle(),Arc::clone(&waits),effect,
            |_request|encode(&Value::I64(19)).unwrap(),
            move|result|{
                assert_eq!(result,Ok(Wake::Scheduled));
                called.store(true,Ordering::Release);
            }).unwrap();
        let AsyncOutcome::Complete(reply)=finished(&job) else{panic!();};
        assert_eq!(decode(&reply).unwrap(),Value::I64(19));
        pool.shutdown();
        assert!(callback.load(Ordering::Acquire));
        assert_eq!(waits.stats().registered,0);
        scheduler.shutdown();
    }
    #[test]
    fn cancelled_queued_intent_is_never_executed_after_worker_pickup(){
        use std::sync::mpsc;
        let mut scheduler=Scheduler::new(1,2);
        let waits=Arc::new(WaitRegistry::new(scheduler.handle(),2).unwrap());
        let mut pool=EffectExecutor::new(1,2).unwrap();
        let (entered_tx,entered_rx)=mpsc::sync_channel(1);
        let (release_tx,release_rx)=mpsc::sync_channel(1);
        pool.handle().try_submit(move||{
            entered_tx.send(()).unwrap();
            release_rx.recv().unwrap();
        }).unwrap();
        entered_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let job=task(&waits,472);
        job.start().unwrap();
        let effect=claim(&job);
        let called=Arc::new(AtomicBool::new(false));
        let marker=Arc::clone(&called);
        try_submit_source_effect(&pool.handle(),Arc::clone(&waits),effect,
            move|_|{
                marker.store(true,Ordering::Release);
                encode(&Value::I64(123)).unwrap()
            },|_|panic!("cancelled effect must not deliver a reply")).unwrap();
        job.cancel();
        release_tx.send(()).unwrap();
        pool.shutdown();
        assert_eq!(finished(&job),
            AsyncOutcome::Failed(AsyncWakeError::Cancelled));
        assert!(!called.load(Ordering::Acquire));
        assert_eq!(waits.stats().registered,0);
        scheduler.shutdown();
    }
    #[test]
    fn closed_pool_rejection_cancels_claimed_request_without_provider_call(){
        let mut scheduler=Scheduler::new(1,2);
        let waits=Arc::new(WaitRegistry::new(scheduler.handle(),2).unwrap());
        let mut pool=EffectExecutor::new(1,1).unwrap();
        pool.shutdown();
        let job=task(&waits,471);
        job.start().unwrap();
        let effect=claim(&job);
        let called=Arc::new(AtomicBool::new(false));
        let marker=Arc::clone(&called);
        assert_eq!(try_submit_source_effect(
            &pool.handle(),Arc::clone(&waits),effect,
            move|_|{marker.store(true,Ordering::Release);vec![]},
            |_|panic!("rejected effect must not deliver a reply")),
            Err(SubmitError::Closed));
        assert_eq!(finished(&job),
            AsyncOutcome::Failed(AsyncWakeError::Cancelled));
        assert!(!called.load(Ordering::Acquire));
        assert_eq!(waits.stats().registered,0);
        scheduler.shutdown();
    }
}

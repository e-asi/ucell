//! Pinned, hot-rebindable per-Actor handler route.
//! The runtime ActorId stays stable. Every handler turn pins its
//! actual native CodeImage until the callback has returned.
use std::panic::{catch_unwind,AssertUnwindSafe};
use std::sync::{Arc,Mutex,RwLock};
use ucell_code_lifetime::{CodeImage,CodeRegistry};
use ucell_runtime::{
    ActorContext,ActorDecision,ActorId,ActorPause,ActorPauseBatch,
    ActorRef,ActorWorkGuard,ExternalWorkError,Runtime,RuntimeError,
};
use super::dispose_guest;

type Handler<M>=Box<dyn FnMut(M,&ActorContext)->ActorDecision+Send+'static>;

struct HandlerVersion<M:Send+'static>{
    /// Guest/native handler closures are destroyed FIRST.
    callback:Mutex<Option<Handler<M>>>,
    /// Native module remains pinned until handler destructor has run.
    image:Option<Arc<CodeImage>>,
}
impl<M:Send+'static> Drop for HandlerVersion<M>{
    fn drop(&mut self){
        // A Rust or FFI callback may execute native unload-sensitive
        // destructors. Run it before dropping the native image pin,
        // and isolate a panic in either destructor independently.
        let handler=self.callback.get_mut()
            .unwrap_or_else(|poisoned|poisoned.into_inner()).take();
        dispose_guest(handler);
        dispose_guest(self.image.take());
    }
}
fn read<T>(lock:&RwLock<T>)->std::sync::RwLockReadGuard<'_,T>{
    lock.read().unwrap_or_else(|poisoned|poisoned.into_inner())
}
fn write<T>(lock:&RwLock<T>)->std::sync::RwLockWriteGuard<'_,T>{
    lock.write().unwrap_or_else(|poisoned|poisoned.into_inner())
}
fn guard<T>(lock:&Mutex<T>)->std::sync::MutexGuard<'_,T>{
    lock.lock().unwrap_or_else(|poisoned|poisoned.into_inner())
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum ActorRouteError{
    WrongActor,
    NotQuiescent,
    StaleHandlerRelease,
    WrongTargetRelease,
    RebindOverwritten,
    BatchLengthMismatch,
    ConcurrentPublication,
}

/// Retains the PREVIOUS handler and native CodeImage pin until the
/// health check has either accepted the new version or restored the old
/// route. Dropping a receipt accepts the current route by releasing the
/// old version (outside the route mutex). Never drop it prematurely
/// while rollback of a staged release remains possible.
#[must_use="retain the old handler until the release health gate succeeds"]
pub struct HandlerRebindReceipt<M:Send+'static>{
    actor:ActorRef<M>,
    selected:Arc<RwLock<Arc<HandlerVersion<M>>>>,
    previous:Option<Arc<HandlerVersion<M>>>,
    installed:Arc<HandlerVersion<M>>,
}
impl<M:Send+'static> HandlerRebindReceipt<M>{
    pub fn actor_id(&self)->ActorId{self.actor.id()}
    /// Restore the exact old handler if this receipt still describes
    /// the currently installed route and the Actor remains quiescent.
    /// On failure the original receipt is returned for operator
    /// reconciliation; ingress remains frozen.
    pub fn rollback(mut self,pause:&ActorPause<M>)
     ->Result<(),(ActorRouteError,Self)>{
        if !pause.belongs_to(&self.actor){
            return Err((ActorRouteError::WrongActor,self));
        }
        if !pause.is_quiescent(){
            return Err((ActorRouteError::NotQuiescent,self));
        }
        let old=Arc::clone(self.previous.as_ref()
            .expect("unconsumed handler receipt holds old version"));
        let replaced={
            let mut current=write(&self.selected);
            if !Arc::ptr_eq(&*current,&self.installed){
                None
            }else{
                Some(std::mem::replace(&mut *current,old))
            }
        };
        match replaced{
            Some(retired)=>{
                // User/native Drop code executes after route unlocking.
                dispose_guest(retired);
                dispose_guest(self.previous.take());
                Ok(())
            }
            None=>Err((ActorRouteError::RebindOverwritten,self))
        }
    }
}
impl<M:Send+'static> Drop for HandlerRebindReceipt<M>{
    fn drop(&mut self){
        if let Some(old)=self.previous.take(){
            dispose_guest(old);
        }
    }
}

/// Read-only pre-resume gate for a complete homogeneous Actor group.
/// Every Actor must be paused, paired with its own stable handler route,
/// and bound to the EXACT active CodeImage Arc. The registry's active
/// epoch is checked again after inspection (ABA-aware).
///
/// This does NOT hold the registry lock until ActorPauseBatch::resume_all:
/// the host must prevent concurrent CodeRegistry publication during
/// the final cutover window.
/// Borrowed read fences pin the exact selected HandlerVersions and
/// exclude concurrent route rebind / rollback writers until released.
/// These locks are short-lived and never cover native callback execution.
pub(crate) struct VerifiedRouteFence<'a,M:Send+'static>{
    _guards:Vec<std::sync::RwLockReadGuard<'a,Arc<HandlerVersion<M>>>>,
}
/// Acquire every route read fence before checking any binding. The
/// resulting token can be held across the Actor pause release boundary.
pub(crate) fn fence_paused_routes<'a,M:Send+'static>(
    batch:&ActorPauseBatch<M>,
    routes:&'a [&'a VersionedActorRoute<M>],
    registry:&CodeRegistry,
)->Result<VerifiedRouteFence<'a,M>,ActorRouteError>{
    if batch.len()!=routes.len(){
        return Err(ActorRouteError::BatchLengthMismatch);
    }
    let (active,epoch)=registry.snapshot_active();
    let mut guards=Vec::with_capacity(routes.len());
    for (pause,route) in batch.pauses().iter().zip(routes.iter()){
        if !pause.belongs_to(&route.actor){
            return Err(ActorRouteError::WrongActor);
        }
        if !pause.is_quiescent(){
            return Err(ActorRouteError::NotQuiescent);
        }
        let selected=read(&route.selected);
        if !Arc::ptr_eq(
            selected.image.as_ref().expect("native image remains pinned"),
            &active
        ){
            return Err(ActorRouteError::WrongTargetRelease);
        }
        guards.push(selected);
    }
    if registry.active_ticket()!=(active.version,epoch){
        return Err(ActorRouteError::ConcurrentPublication);
    }
    Ok(VerifiedRouteFence{_guards:guards})
}
/// Read-only check that releases every per-route read fence immediately.
/// The final VM resume path uses fence_paused_routes and keeps the guards
/// live while it releases Actor admission, closing check-versus-rebind.
pub fn verify_paused_routes<M:Send+'static>(
    batch:&ActorPauseBatch<M>,
    routes:&[&VersionedActorRoute<M>],
    registry:&CodeRegistry,
)->Result<(),ActorRouteError>{
    let _fence=fence_paused_routes(batch,routes,registry)?;
    Ok(())
}

/// One explicitly registered external async/FFI operation.
///
/// The lease pins the exact native HandlerVersion selected at its
/// start, even if the CodeRegistry default changes. Its Actor work
/// guard keeps the Actor out of quiescence until AFTER guest-native
/// cleanup drops the code-image pin. No I/O executor is implied.
#[must_use="keep this pin until native completion and teardown"]
pub struct NativeWorkLease<M:Send+'static>{
    image:Option<Arc<HandlerVersion<M>>>,
    guard:Option<ActorWorkGuard<M>>,
    cleanup:Vec<Box<dyn FnOnce()+Send+'static>>,
}
impl<M:Send+'static> NativeWorkLease<M>{
    pub fn actor_id(&self)->ActorId{
        self.guard.as_ref().expect("native lease is active").actor_id()
    }
    pub fn release_id(&self)->[u8;32]{
        self.image.as_ref().expect("native image remains pinned")
            .image.as_ref().expect("versioned image").release_id
    }
    pub fn code_version(&self)->u64{
        self.image.as_ref().expect("native image remains pinned")
            .image.as_ref().expect("versioned image").version
    }
    /// Register a completion/cancellation cleanup callback that must
    /// run while this lease still pins the originating CodeImage.
    ///
    /// Every callback executes exactly once on finish/Drop, in the
    /// registration order, and OUTSIDE Actor mailbox/route locks.
    /// Multiple callbacks are deferred together; registering another
    /// one never prematurely frees a previous native resource.
    /// One callback's panic is isolated from all later callbacks,
    /// and does not prevent the Actor work counter from releasing.
    pub fn with_cleanup<F>(mut self,callback:F)->Self
    where F:FnOnce()+Send+'static{
        self.cleanup.push(Box::new(callback));
        self
    }
    /// Call once the I/O executor has finished using its native
    /// resources. The cleanup hook (if any) runs before the last pin
    /// and Actor external-work barrier are released.
    pub fn complete(self){drop(self);}
}
impl<M:Send+'static> Drop for NativeWorkLease<M>{
    fn drop(&mut self){
        // Unpin the old callback/image FIRST. Releasing the Actor work
        // guard last is what permits a waiting upgrade safepoint to
        // become quiescent without racing native destructor cleanup.
        for cleanup in self.cleanup.drain(..){
            let outcome=catch_unwind(AssertUnwindSafe(cleanup));
            if let Err(payload)=outcome{
                dispose_guest(payload);
            }
        }
        dispose_guest(self.image.take());
        drop(self.guard.take());
    }
}

/// A stable ActorRef backed by a replaceable handler implementation.
///
/// A worker snapshots an `Arc<HandlerVersion>` under a short read lock,
/// releases the route lock, and executes the callback while that Arc
/// keeps its associated CodeImage alive. No old DLL/SO symbol may be
/// unloaded while a turn still holds this snapshot.
///
/// Switching handlers REQUIRES a paused and quiescent ActorPause token,
/// and checks the previous Release ID so a stale control request
/// cannot blindly overwrite a newer native dispatch route.
///
/// The host is still responsible for signed-image, ABI and FFI
/// verification before installing a new Rust/native callback.
pub struct VersionedActorRoute<M:Send+'static>{
    actor:ActorRef<M>,
    selected:Arc<RwLock<Arc<HandlerVersion<M>>>>,
}
impl<M:Send+'static> VersionedActorRoute<M>{
    pub fn spawn<F>(
        runtime:&Runtime,capacity:usize,image:Arc<CodeImage>,handler:F,
    )->Result<Self,RuntimeError>
    where F:FnMut(M,&ActorContext)->ActorDecision+Send+'static{
        let initial=Arc::new(HandlerVersion{
            image:Some(image),
            callback:Mutex::new(Some(Box::new(handler) as Handler<M>)),
        });
        let selected=Arc::new(RwLock::new(initial));
        let route=Arc::clone(&selected);
        let actor=runtime.spawn(capacity,move |message:M,ctx:&ActorContext|{
            // Snapshot the old/new version first, WITHOUT holding the
            // route lock while native user code executes.
            let invocation=Arc::clone(&*read(&route));
            let mut callback=guard(&invocation.callback);
            (callback.as_mut().expect("installed native Handler remains live"))
                (message,ctx)
        })?;
        Ok(Self{actor,selected})
    }
    pub fn actor(&self)->&ActorRef<M>{&self.actor}
    /// Register a native/async operation against the Actor pause
    /// mutex BEFORE reading the current HandlerVersion. If a pause
    /// won the race, admission fails; otherwise the returned work
    /// lease is counted by the pause/exit barriers and pins the exact
    /// originating release until completion.
    pub fn try_begin_native_work(&self)
        ->Result<NativeWorkLease<M>,ExternalWorkError>{
        let guard=self.actor.try_begin_external_work()?;
        let image=Arc::clone(&*read(&self.selected));
        Ok(NativeWorkLease{
            image:Some(image),guard:Some(guard),cleanup:Vec::new(),
        })
    }
    /// Observational snapshot of the currently installed dispatch
    /// route; external code-image publishers may move independently.
    pub fn current_release(&self)->(u64,[u8;32]){
        let snapshot=read(&self.selected);
        let image=snapshot.image.as_ref().expect("native CodeImage pin exists");
        (image.version,image.release_id)
    }
    /// Rebind to the currently ACTIVE CodeRegistry image. No handler
    /// is replaced if the ActorPause is for another Actor, is not
    /// quiescent, or the expected PREVIOUS Release ID differs.
    ///
    /// Because registry publication and route replacement use separate
    /// locks, the host must enforce a single-writer release epoch and
    /// retain all pause tokens until its final consistency check.
    pub fn rebind<F>(
        &self,pause:&ActorPause<M>,registry:&CodeRegistry,
        expected_previous_release:[u8;32],
        expected_target_release:[u8;32],handler:F,
    )->Result<HandlerRebindReceipt<M>,ActorRouteError>
    where F:FnMut(M,&ActorContext)->ActorDecision+Send+'static{
        if !pause.belongs_to(&self.actor){
            dispose_guest(handler);
            return Err(ActorRouteError::WrongActor);
        }
        if !pause.is_quiescent(){
            dispose_guest(handler);
            return Err(ActorRouteError::NotQuiescent);
        }
        let target=registry.active();
        if target.release_id!=expected_target_release{
            dispose_guest(handler);
            return Err(ActorRouteError::WrongTargetRelease);
        }
        let next=Arc::new(HandlerVersion{
            image:Some(target),
            callback:Mutex::new(Some(Box::new(handler) as Handler<M>)),
        });
        let previous={
            let mut current=write(&self.selected);
            if current.image.as_ref().expect("image pin").release_id
                !=expected_previous_release{
                None
            }else{
                Some(std::mem::replace(&mut *current,Arc::clone(&next)))
            }
        };
        match previous{
            Some(old)=>Ok(HandlerRebindReceipt{
                actor:self.actor.clone(),
                selected:Arc::clone(&self.selected),
                previous:Some(old),
                installed:next,
            }),
            None=>{
                dispose_guest(next);
                Err(ActorRouteError::StaleHandlerRelease)
            }
        }
    }
    /// A per-Actor proof needed by the host before re-opening ingress:
    /// the paused Actor's selected handler is pinned to the image
    /// CURRENTLY published as the registry default.
    ///
    /// This is an observation, NOT a cross-lock atomic commit. The
    /// host must fence external registry writers during this gate.
    pub fn verifies_active_binding(
        &self,pause:&ActorPause<M>,registry:&CodeRegistry,
    )->bool{
        if !pause.belongs_to(&self.actor)||!pause.is_quiescent(){
            return false;
        }
        let published=registry.active();
        let selected=read(&self.selected);
        Arc::ptr_eq(
            selected.image.as_ref().expect("native image pin exists"),
            &published
        )
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use std::sync::atomic::{AtomicUsize,Ordering};
    use std::time::{Duration,Instant};

    fn image(version:u64)->CodeImage{
        CodeImage::new(version,[version as u8;32],1,())
    }
    fn until(mut condition:impl FnMut()->bool){
        let limit=Instant::now()+Duration::from_secs(3);
        while !condition(){
            assert!(Instant::now()<limit);
            std::thread::yield_now();
        }
    }
    #[test]
    fn failed_multi_actor_route_verification_releases_previously_held_fences(){
        let registry=CodeRegistry::new(image(1),3).unwrap();
        let mut vm=Runtime::new(2,1).unwrap();
        let first=VersionedActorRoute::spawn(
            &vm,2,registry.active(),|_:u64,_|ActorDecision::Continue,
        ).unwrap();
        let second=VersionedActorRoute::spawn(
            &vm,2,registry.active(),|_:u64,_|ActorDecision::Continue,
        ).unwrap();
        let pauses=ActorPauseBatch::acquire(&[first.actor(),second.actor()]).unwrap();
        assert!(pauses.all_quiescent());
        let mismatched=[&first,&first];
        assert!(matches!(
            fence_paused_routes(&pauses,&mismatched,&registry),
            Err(ActorRouteError::WrongActor)
        ));
        assert!(first.selected.try_write().is_ok(),
            "failed batch verification must release earlier read fences");
        let correct=[&first,&second];
        let fence=fence_paused_routes(&pauses,&correct,&registry).unwrap();
        assert!(first.selected.try_write().is_err());
        assert!(second.selected.try_write().is_err());
        drop(fence);
        assert!(matches!(pauses.resume_all(),Ok(2)));
        vm.shutdown();
    }

    #[test]
    fn verified_route_fence_excludes_rebind_writers_until_released(){
        let registry=CodeRegistry::new(image(1),3).unwrap();
        let mut vm=Runtime::new(1,1).unwrap();
        let route=VersionedActorRoute::spawn(
            &vm,3,registry.active(),
            |_:u64,_|ActorDecision::Continue,
        ).unwrap();
        let pauses=ActorPauseBatch::acquire(&[route.actor()]).unwrap();
        assert!(pauses.all_quiescent());
        // The final gate holds an actual read guard, not merely a
        // snapshot which a competing route writer could invalidate.
        let routes=[&route];
        let fence=fence_paused_routes(&pauses,&routes,&registry).unwrap();
        assert!(route.selected.try_write().is_err(),
            "no route writer may slip across the verification boundary");
        drop(fence);
        assert!(route.selected.try_write().is_ok(),
            "the final fence must release its read guards");
        assert!(matches!(pauses.resume_all(),Ok(1)));
        assert!(route.actor().try_send(1).is_ok());
        vm.shutdown();
    }

    #[test]
    fn async_native_cleanup_hooks_do_not_run_before_completion(){
        let registry=CodeRegistry::new(image(1),2).unwrap();
        let mut runtime=Runtime::new(1,1).unwrap();
        let route=VersionedActorRoute::spawn(
            &runtime,3,registry.active(),|_:u64,_|ActorDecision::Continue
        ).unwrap();
        let finished=Arc::new(AtomicUsize::new(0));
        let first=Arc::clone(&finished);
        let second=Arc::clone(&finished);
        let lease=route.try_begin_native_work().unwrap()
            .with_cleanup(move||{
                assert_eq!(first.fetch_add(1,Ordering::SeqCst),0);
                panic!("first native cleanup failed");
            })
            .with_cleanup(move||{
                assert_eq!(second.fetch_add(1,Ordering::SeqCst),1);
            });
        assert_eq!(finished.load(Ordering::SeqCst),0,
            "registering a second cleanup may not free the first");
        let pause=route.actor().request_pause_after_drain().unwrap();
        assert!(!pause.is_quiescent());
        lease.complete();
        assert_eq!(finished.load(Ordering::SeqCst),2);
        assert!(pause.is_quiescent());
        assert!(pause.resume());
        runtime.shutdown();
    }
    #[test]
    fn native_async_cleanup_runs_before_safepoint_even_if_callback_panics(){
        use std::sync::atomic::AtomicBool;
        let registry=CodeRegistry::new(image(1),2).unwrap();
        let mut runtime=Runtime::new(1,1).unwrap();
        let route=VersionedActorRoute::spawn(
            &runtime,3,registry.active(),|_:u64,_|ActorDecision::Continue
        ).unwrap();
        let cleaned=Arc::new(AtomicBool::new(false));
        let cleaned_flag=Arc::clone(&cleaned);
        let actor=route.actor().clone();
        let lease=route.try_begin_native_work().unwrap().with_cleanup(move||{
            assert_eq!(actor.status().external_work,1);
            assert!(!actor.is_paused());
            cleaned_flag.store(true,Ordering::SeqCst);
            panic!("guest native completion cleanup failed");
        });
        let pause=route.actor().request_pause_after_drain().unwrap();
        assert!(!pause.is_quiescent());
        lease.complete();
        assert!(cleaned.load(Ordering::SeqCst));
        assert_eq!(route.actor().status().external_work,0);
        assert!(pause.is_quiescent(),
            "panic in callback cleanup cannot strand external work");
        assert!(pause.resume());
        runtime.shutdown();
    }
    #[test]
    fn asynchronous_completion_thread_keeps_old_code_pinned_until_finished(){
        use std::sync::{mpsc,atomic::AtomicBool};
        let unloaded=Arc::new(AtomicBool::new(false));
        struct Native(Arc<AtomicBool>);
        impl Drop for Native{
            fn drop(&mut self){self.0.store(true,Ordering::SeqCst);}
        }
        let registry=CodeRegistry::new(
            CodeImage::new(1,[1;32],1,Native(Arc::clone(&unloaded))),3
        ).unwrap();
        let mut runtime=Runtime::new(1,1).unwrap();
        let route=VersionedActorRoute::spawn(
            &runtime,3,registry.active(),|_:u64,_|ActorDecision::Continue
        ).unwrap();
        let (started_tx,started_rx)=mpsc::channel();
        let (resume_tx,resume_rx)=mpsc::channel();
        let code_pin=route.try_begin_native_work().unwrap();
        let worker=std::thread::spawn(move||{
            started_tx.send(code_pin.release_id()).unwrap();
            resume_rx.recv().unwrap();
            code_pin.complete();
        });
        assert_eq!(started_rx.recv_timeout(Duration::from_secs(2)),Ok([1;32]));
        registry.stage(image(2)).unwrap();
        drop(registry.activate(2).unwrap());
        let pause=route.actor().request_pause_after_drain().unwrap();
        assert!(!pause.is_quiescent());
        assert_eq!(registry.reclaim(),Vec::<u64>::new());
        assert!(!unloaded.load(Ordering::SeqCst));
        resume_tx.send(()).unwrap();
        worker.join().unwrap();
        assert!(pause.is_quiescent());
        let receipt=route.rebind(&pause,&registry,[1;32],[2;32],
            |_:u64,_|ActorDecision::Continue).unwrap();
        drop(receipt);
        assert!(pause.resume());
        assert_eq!(registry.reclaim(),vec![1]);
        assert!(unloaded.load(Ordering::SeqCst));
        runtime.shutdown();
    }
    #[test]
    fn pinned_native_async_work_delays_hot_release_until_completion(){
        let registry=CodeRegistry::new(image(1),3).unwrap();
        let mut runtime=Runtime::new(1,1).unwrap();
        let route=VersionedActorRoute::spawn(
            &runtime,4,registry.active(),|_:u64,_|ActorDecision::Continue
        ).unwrap();
        let work=route.try_begin_native_work().unwrap();
        assert_eq!((work.code_version(),work.release_id()),(1,[1;32]));
        assert_eq!(route.actor().status().external_work,1);
        registry.stage(image(2)).unwrap();
        drop(registry.activate(2).unwrap());
        let pause=route.actor().request_pause_after_drain().unwrap();
        assert!(!pause.is_quiescent());
        assert_eq!(route.try_begin_native_work().err(),
            Some(ExternalWorkError::Closed));
        assert!(matches!(
            route.rebind(&pause,&registry,[1;32],[2;32],
                |_:u64,_|ActorDecision::Continue),
            Err(ActorRouteError::NotQuiescent)
        ));
        work.complete();
        assert!(pause.is_quiescent());
        let receipt=route.rebind(&pause,&registry,[1;32],[2;32],
            |_:u64,_|ActorDecision::Continue).unwrap();
        assert!(route.verifies_active_binding(&pause,&registry));
        drop(receipt);
        assert!(pause.resume());
        runtime.shutdown();
    }
    #[test]
    fn external_native_work_completion_allows_one_terminal_exit_notification(){
        use std::sync::mpsc;
        let registry=CodeRegistry::new(image(1),2).unwrap();
        let mut runtime=Runtime::new(1,1).unwrap();
        let route=VersionedActorRoute::spawn(
            &runtime,3,registry.active(),|_:u64,_|ActorDecision::Continue
        ).unwrap();
        let (tx,rx)=mpsc::sync_channel(2);
        route.actor().watch_exit(tx).unwrap();
        let a=route.try_begin_native_work().unwrap();
        let b=route.try_begin_native_work().unwrap();
        assert!(route.actor().close());
        assert!(!route.actor().is_quiescent());
        a.complete();
        assert!(rx.try_recv().is_err());
        b.complete();
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap().reason,
            ucell_runtime::StopReason::ExplicitClose);
        assert!(rx.try_recv().is_err());
        assert!(route.actor().is_quiescent());
        runtime.shutdown();
    }
    #[test]
    fn grouped_gate_refuses_to_resume_mixed_handler_releases(){
        let registry=CodeRegistry::new(image(1),4).unwrap();
        let mut runtime=Runtime::new(2,1).unwrap();
        let first=VersionedActorRoute::spawn(
            &runtime,4,registry.active(),|_:u64,_|ActorDecision::Continue
        ).unwrap();
        let second=VersionedActorRoute::spawn(
            &runtime,4,registry.active(),|_:u64,_|ActorDecision::Continue
        ).unwrap();
        let paused=ActorPauseBatch::acquire(
            &[first.actor(),second.actor()]
        ).unwrap();
        assert!(paused.all_quiescent());
        registry.stage(image(2)).unwrap();
        drop(registry.activate(2).unwrap());
        let first_receipt=first.rebind(
            &paused.pauses()[0],&registry,[1;32],[2;32],
            |_:u64,_|ActorDecision::Continue
        ).unwrap();
        assert_eq!(
            verify_paused_routes(&paused,&[&first,&second],&registry),
            Err(ActorRouteError::WrongTargetRelease)
        );
        let second_receipt=second.rebind(
            &paused.pauses()[1],&registry,[1;32],[2;32],
            |_:u64,_|ActorDecision::Continue
        ).unwrap();
        assert_eq!(verify_paused_routes(
            &paused,&[&first,&second],&registry
        ),Ok(()));
        assert_eq!(
            verify_paused_routes(&paused,&[&second,&first],&registry),
            Err(ActorRouteError::WrongActor)
        );
        drop(first_receipt);
        drop(second_receipt);
        assert!(matches!(paused.resume_all(),Ok(2)));
        assert!(first.actor().try_send(1).is_ok());
        assert!(second.actor().try_send(2).is_ok());
        runtime.shutdown();
    }
    #[test]
    fn paused_actor_rebinds_from_old_to_new_pinned_handler(){
        let registry=CodeRegistry::new(image(1),3).unwrap();
        let mut runtime=Runtime::new(1,1).unwrap();
        let old=Arc::new(AtomicUsize::new(0));
        let old_count=Arc::clone(&old);
        let route=VersionedActorRoute::spawn(
            &runtime,4,registry.active(),move |_:u64,_|{
                old_count.fetch_add(1,Ordering::SeqCst);
                ActorDecision::Continue
            }
        ).unwrap();
        route.actor().try_send(1).unwrap();
        until(||old.load(Ordering::SeqCst)==1);
        registry.stage(image(2)).unwrap();
        drop(registry.activate(2).unwrap());
        let pause=route.actor().request_pause_after_drain().unwrap();
        // The handler increments old_count before its complete turn
        // returns to the scheduler and publishes the pause safepoint.
        until(||pause.is_quiescent());
        assert!(!route.verifies_active_binding(&pause,&registry));
        let new=Arc::new(AtomicUsize::new(0));
        let new_count=Arc::clone(&new);
        let receipt=route.rebind(&pause,&registry,[1;32],[2;32],
            move |_:u64,_|{
                new_count.fetch_add(1,Ordering::SeqCst);
                ActorDecision::Continue
            }).unwrap();
        assert!(route.verifies_active_binding(&pause,&registry));
        assert_eq!(route.current_release(),(2,[2;32]));
        drop(receipt); // health gate accepted; old route no longer needed
        assert!(pause.resume());
        route.actor().try_send(2).unwrap();
        until(||new.load(Ordering::SeqCst)==1);
        assert_eq!(old.load(Ordering::SeqCst),1);
        runtime.shutdown();
    }
    #[test]
    fn native_route_rejects_foreign_runtime_actor_even_with_equal_numeric_id(){
        let registry=CodeRegistry::new(image(1),3).unwrap();
        let mut left_runtime=Runtime::new(1,1).unwrap();
        let mut right_runtime=Runtime::new(1,1).unwrap();
        let left=VersionedActorRoute::spawn(
            &left_runtime,3,registry.active(),
            |_:u64,_|ActorDecision::Continue
        ).unwrap();
        let right=VersionedActorRoute::spawn(
            &right_runtime,3,registry.active(),
            |_:u64,_|ActorDecision::Continue
        ).unwrap();
        assert_eq!(left.actor().id(),right.actor().id(),
            "independent runtimes may reuse the same local ActorId");
        let token=right.actor().request_pause_after_drain().unwrap();
        assert!(matches!(
            left.rebind(&token,&registry,[1;32],[1;32],
                |_:u64,_|ActorDecision::Stop),
            Err(ActorRouteError::WrongActor)
        ));
        assert!(!left.verifies_active_binding(&token,&registry));
        assert_eq!(left.current_release(),(1,[1;32]));
        assert!(token.resume());
        left_runtime.shutdown();
        right_runtime.shutdown();
    }
    #[test]
    fn route_rejects_wrong_actor_pause_and_stale_previous_release(){
        let registry=CodeRegistry::new(image(1),3).unwrap();
        let mut runtime=Runtime::new(1,1).unwrap();
        let first=VersionedActorRoute::spawn(
            &runtime,3,registry.active(),|_:u64,_|ActorDecision::Continue
        ).unwrap();
        let second=VersionedActorRoute::spawn(
            &runtime,3,registry.active(),|_:u64,_|ActorDecision::Continue
        ).unwrap();
        let other_pause=second.actor().request_pause_after_drain().unwrap();
        assert!(matches!(
            first.rebind(&other_pause,&registry,[1;32],[1;32],
                |_:u64,_|ActorDecision::Stop),
            Err(ActorRouteError::WrongActor)
        ));
        assert!(other_pause.resume());
        let pause=first.actor().request_pause_after_drain().unwrap();
        assert!(matches!(
            first.rebind(&pause,&registry,[9;32],[1;32],
                |_:u64,_|ActorDecision::Stop),
            Err(ActorRouteError::StaleHandlerRelease)
        ));
        assert_eq!(first.current_release(),(1,[1;32]));
        assert!(pause.resume());
        runtime.shutdown();
    }
    #[test]
    fn handler_destructor_runs_while_native_image_is_still_pinned(){
        use std::sync::atomic::AtomicBool;
        struct NativeModule(Arc<AtomicBool>);
        impl Drop for NativeModule{
            fn drop(&mut self){
                self.0.store(true,Ordering::SeqCst);
            }
        }
        struct HandlerCapture(Arc<AtomicBool>,Arc<AtomicUsize>);
        impl Drop for HandlerCapture{
            fn drop(&mut self){
                assert!(!self.0.load(Ordering::SeqCst),
                    "handler destructor must run BEFORE native CodeImage unload");
                self.1.fetch_add(1,Ordering::SeqCst);
            }
        }
        let unloaded=Arc::new(AtomicBool::new(false));
        let destroyed=Arc::new(AtomicUsize::new(0));
        let old=Arc::new(CodeImage::new(1,[1;32],1,
            NativeModule(Arc::clone(&unloaded))));
        let image_pin=Arc::clone(&old);
        let capture=HandlerCapture(
            Arc::clone(&unloaded),Arc::clone(&destroyed));
        let mut runtime=Runtime::new(1,1).unwrap();
        let route=VersionedActorRoute::spawn(&runtime,3,image_pin,
            move |_:u64,_|{
                let _keep_alive=&capture;
                ActorDecision::Continue
            }).unwrap();
        let registry=CodeRegistry::new(image(2),2).unwrap();
        let pause=route.actor().request_pause_after_drain().unwrap();
        let receipt=route.rebind(&pause,&registry,[1;32],[2;32],
            |_:u64,_|ActorDecision::Continue).unwrap();
        drop(old);
        drop(receipt);
        assert_eq!(destroyed.load(Ordering::SeqCst),1);
        assert!(unloaded.load(Ordering::SeqCst));
        assert!(pause.resume());
        runtime.shutdown();
    }
    #[test]
    fn handler_receipt_rolls_back_exact_previous_handler_after_rejected_release(){
        let registry=CodeRegistry::new(image(1),3).unwrap();
        let mut runtime=Runtime::new(1,1).unwrap();
        let old=Arc::new(AtomicUsize::new(0));
        let old_handle=Arc::clone(&old);
        let route=VersionedActorRoute::spawn(
            &runtime,4,registry.active(),move |_:u64,_|{
                old_handle.fetch_add(1,Ordering::SeqCst);
                ActorDecision::Continue
            }
        ).unwrap();
        registry.stage(image(2)).unwrap();
        drop(registry.activate(2).unwrap());
        let pause=route.actor().request_pause_after_drain().unwrap();
        let receipt=route.rebind(&pause,&registry,[1;32],[2;32],
            |_:u64,_|ActorDecision::Stop).unwrap();
        assert_eq!(route.current_release(),(2,[2;32]));
        drop(registry.activate(1).unwrap());
        assert!(receipt.rollback(&pause).is_ok());
        assert_eq!(route.current_release(),(1,[1;32]));
        assert!(route.verifies_active_binding(&pause,&registry));
        assert!(pause.resume());
        route.actor().try_send(3).unwrap();
        until(||old.load(Ordering::SeqCst)==1);
        runtime.shutdown();
    }
    #[test]
    fn route_rejects_wrong_target_release_without_modifying_handler(){
        let registry=CodeRegistry::new(image(1),3).unwrap();
        let mut runtime=Runtime::new(1,1).unwrap();
        let route=VersionedActorRoute::spawn(
            &runtime,3,registry.active(),|_:u64,_|ActorDecision::Continue
        ).unwrap();
        let pause=route.actor().request_pause_after_drain().unwrap();
        assert!(matches!(
            route.rebind(&pause,&registry,[1;32],[9;32],
                |_:u64,_|ActorDecision::Stop),
            Err(ActorRouteError::WrongTargetRelease)
        ));
        assert_eq!(route.current_release(),(1,[1;32]));
        assert!(pause.resume());
        runtime.shutdown();
    }
    #[test]
    fn code_image_is_pinned_by_route_even_after_registry_reclaim(){
        use std::sync::atomic::AtomicBool;
        struct NativeImage(Arc<AtomicBool>);
        impl Drop for NativeImage{
            fn drop(&mut self){self.0.store(true,Ordering::SeqCst);}
        }
        let unloaded=Arc::new(AtomicBool::new(false));
        let registry=CodeRegistry::new(
            CodeImage::new(1,[1;32],1,NativeImage(Arc::clone(&unloaded))),
            3
        ).unwrap();
        let mut runtime=Runtime::new(1,1).unwrap();
        let route=VersionedActorRoute::spawn(
            &runtime,3,registry.active(),|_:u64,_|ActorDecision::Continue
        ).unwrap();
        registry.stage(image(2)).unwrap();
        drop(registry.activate(2).unwrap());
        assert_eq!(registry.reclaim(),Vec::<u64>::new());
        assert!(!unloaded.load(Ordering::SeqCst));
        let pause=route.actor().request_pause_after_drain().unwrap();
        let receipt=route.rebind(&pause,&registry,[1;32],[2;32],
            |_:u64,_|ActorDecision::Continue).unwrap();
        assert_eq!(registry.reclaim(),Vec::<u64>::new(),
            "rollback receipt still pins the former CodeImage");
        drop(receipt);
        assert!(pause.resume());
        assert_eq!(registry.reclaim(),vec![1]);
        assert!(unloaded.load(Ordering::SeqCst));
        runtime.shutdown();
    }
}

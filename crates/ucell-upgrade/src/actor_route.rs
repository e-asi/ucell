//! Pinned, hot-rebindable per-Actor handler route.
//! The runtime ActorId stays stable. Every handler turn pins its
//! actual native CodeImage until the callback has returned.
use std::sync::{Arc,Mutex,RwLock};
use ucell_code_lifetime::{CodeImage,CodeRegistry};
use ucell_runtime::{
    ActorContext,ActorDecision,ActorId,ActorPause,ActorPauseBatch,
    ActorRef,Runtime,RuntimeError,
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
pub fn verify_paused_routes<M:Send+'static>(
    batch:&ActorPauseBatch<M>,
    routes:&[&VersionedActorRoute<M>],
    registry:&CodeRegistry,
)->Result<(),ActorRouteError>{
    if batch.len()!=routes.len(){
        return Err(ActorRouteError::BatchLengthMismatch);
    }
    let (active,epoch)=registry.snapshot_active();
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
    }
    if registry.active_ticket()!=(active.version,epoch){
        return Err(ActorRouteError::ConcurrentPublication);
    }
    Ok(())
}
/// A stable ActorRef backed by a replaceable handler implementation.
///
/// A worker snapshots an Arc<HandlerVersion> under a short read lock,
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
        assert!(pause.is_quiescent());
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

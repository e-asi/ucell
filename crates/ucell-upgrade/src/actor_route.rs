//! Pinned, hot-rebindable per-Actor handler route.
//! The runtime ActorId stays stable. Every handler turn pins its
//! actual native CodeImage until the callback has returned.
use std::sync::{Arc,Mutex,RwLock};
use ucell_code_lifetime::{CodeImage,CodeRegistry};
use ucell_runtime::{
    ActorContext,ActorDecision,ActorPause,ActorRef,Runtime,RuntimeError,
};
use super::dispose_guest;

type Handler<M>=Box<dyn FnMut(M,&ActorContext)->ActorDecision+Send+'static>;

struct HandlerVersion<M:Send+'static>{
    /// The code image is pinned for the ENTIRE handler call, not just
    /// for the moment the registry default is read.
    image:Arc<CodeImage>,
    callback:Mutex<Handler<M>>,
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
            image,callback:Mutex::new(Box::new(handler) as Handler<M>),
        });
        let selected=Arc::new(RwLock::new(initial));
        let route=Arc::clone(&selected);
        let actor=runtime.spawn(capacity,move |message:M,ctx:&ActorContext|{
            // Snapshot the old/new version first, WITHOUT holding the
            // route lock while native user code executes.
            let invocation=Arc::clone(&*read(&route));
            let mut callback=guard(&invocation.callback);
            (*callback)(message,ctx)
        })?;
        Ok(Self{actor,selected})
    }
    pub fn actor(&self)->&ActorRef<M>{&self.actor}
    /// Observational snapshot of the currently installed dispatch
    /// route; external code-image publishers may move independently.
    pub fn current_release(&self)->(u64,[u8;32]){
        let snapshot=read(&self.selected);
        (snapshot.image.version,snapshot.image.release_id)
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
        expected_previous_release:[u8;32],handler:F,
    )->Result<(),ActorRouteError>
    where F:FnMut(M,&ActorContext)->ActorDecision+Send+'static{
        if pause.actor_id()!=self.actor.id(){
            dispose_guest(handler);
            return Err(ActorRouteError::WrongActor);
        }
        if !pause.is_quiescent(){
            dispose_guest(handler);
            return Err(ActorRouteError::NotQuiescent);
        }
        let next=Arc::new(HandlerVersion{
            image:registry.active(),
            callback:Mutex::new(Box::new(handler) as Handler<M>),
        });
        let previous={
            let mut current=write(&self.selected);
            if current.image.release_id!=expected_previous_release{
                None
            }else{
                Some(std::mem::replace(&mut *current,Arc::clone(&next)))
            }
        };
        match previous{
            Some(old)=>{
                // The old handler may run native image unload or custom
                // user Drop code. Never execute it under route locks.
                dispose_guest(old);
                Ok(())
            }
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
        if pause.actor_id()!=self.actor.id()||!pause.is_quiescent(){
            return false;
        }
        let published=registry.active();
        let selected=read(&self.selected);
        Arc::ptr_eq(&selected.image,&published)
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
        assert_eq!(route.rebind(&pause,&registry,[1;32],move |_:u64,_|{
            new_count.fetch_add(1,Ordering::SeqCst);
            ActorDecision::Continue
        }),Ok(()));
        assert!(route.verifies_active_binding(&pause,&registry));
        assert_eq!(route.current_release(),(2,[2;32]));
        assert!(pause.resume());
        route.actor().try_send(2).unwrap();
        until(||new.load(Ordering::SeqCst)==1);
        assert_eq!(old.load(Ordering::SeqCst),1);
        runtime.shutdown();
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
        assert_eq!(first.rebind(&other_pause,&registry,[1;32],
            |_:u64,_|ActorDecision::Stop),Err(ActorRouteError::WrongActor));
        assert!(other_pause.resume());
        let pause=first.actor().request_pause_after_drain().unwrap();
        assert_eq!(first.rebind(&pause,&registry,[9;32],
            |_:u64,_|ActorDecision::Stop),
            Err(ActorRouteError::StaleHandlerRelease));
        assert_eq!(first.current_release(),(1,[1;32]));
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
        route.rebind(&pause,&registry,[1;32],
            |_:u64,_|ActorDecision::Continue).unwrap();
        assert!(pause.resume());
        assert_eq!(registry.reclaim(),vec![1]);
        assert!(unloaded.load(Ordering::SeqCst));
        runtime.shutdown();
    }
}

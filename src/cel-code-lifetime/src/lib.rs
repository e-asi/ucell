//! Version-pinned code snapshots. Raw execution pointers must never outlive
//! a CodeImage Arc; only closure-scoped native symbol use is permitted later.
use std::any::Any;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::panic::{catch_unwind,AssertUnwindSafe};
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
/// Final drops of native keepalive objects are untrusted guest code.
/// Neither a DLL/SO shutdown panic nor its panic-payload destructor
/// should stop reclamation of the remaining retired images.
///
/// A second panicking payload is intentionally leaked rather than
/// letting the third unwind escape the runtime maintenance thread.
fn isolate_native_drop<F:FnOnce()>(dispose:F){
    if let Err(payload)=catch_unwind(AssertUnwindSafe(dispose)){
        if let Err(nested)=catch_unwind(AssertUnwindSafe(||drop(payload))){
            std::mem::forget(nested);
        }
    }
}
fn dispose_retired_image(image:Arc<CodeImage>){
    isolate_native_drop(||drop(image));
}
pub struct CodeImage {
    pub version: u64,
    pub release_id: [u8; 32],
    pub state_schema: u32,
    /// Can hold a loaded native image, resource table or FFI registration;
    /// dropping the last guard drops attached resources.
    keepalive: Arc<dyn Any + Send + Sync>,
}
impl std::fmt::Debug for CodeImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CodeImage").field("version", &self.version)
            .field("release_id", &self.release_id)
            .field("state_schema", &self.state_schema).finish()
    }
}
impl CodeImage {
    pub fn new<T: Any + Send + Sync>(
        version: u64, release_id: [u8; 32], state_schema: u32, keepalive: T,
    ) -> Self {
        Self { version, release_id, state_schema, keepalive: Arc::new(keepalive) }
    }
    pub fn resource<T: Any>(&self) -> Option<&T> { self.keepalive.downcast_ref() }
}

#[derive(Debug, PartialEq, Eq)]
pub enum RegistryError { Duplicate, Unknown, RetentionLimit, ActiveChanged, EpochExhausted, PublicationBusy }

struct RegistryState {
    active: u64,
    // Monotonically increasing publication generation. Version A -> B -> A
    // must NOT compare equal to the original A snapshot (ABA defense).
    epoch: u64,
    entries: BTreeMap<u64, Arc<CodeImage>>,
}
pub struct CodeRegistry {
    // One process-local publication writer through migration, handler
    // rebinding and final Actor resume. Readers and pinned callbacks
    // do not acquire it. All activation paths MUST respect this fence.
    publication: Mutex<()>,
    state: Mutex<RegistryState>,
    max_versions: usize,
}
/// Exclusive process-local publisher lease. Hold it across Actor pause,
/// CodeRegistry publication, state/Handler migration and final resume.
///
/// It is intentionally NOT Clone; ordinary activate() APIs fail with
/// PublicationBusy while this guard exists, instead of silently
/// overwriting a half-migrated release. Actor callbacks and read-only
/// registry queries remain independent of this lock.
#[must_use="keep publication ownership until all paused Actors are resumed"]
pub struct PublicationPermit<'a>{
    registry:&'a CodeRegistry,
    _guard:MutexGuard<'a,()>,
}
impl<'a> PublicationPermit<'a>{
    pub fn belongs_to(&self,registry:&CodeRegistry)->bool{
        std::ptr::eq(self.registry,registry)
    }
    pub fn snapshot_active(&self)->(Arc<CodeImage>,u64){
        self.registry.snapshot_active()
    }
    pub fn activate_if_snapshot(
        &self,expected_active:u64,expected_epoch:u64,version:u64
    )->Result<(Arc<CodeImage>,u64),RegistryError>{
        self.registry.activate_if_snapshot_inner(expected_active,expected_epoch,version)
    }
    pub fn activate(&self,version:u64)->Result<Arc<CodeImage>,RegistryError>{
        self.registry.activate_inner(version)
    }
}
impl CodeRegistry {
    /// Acquire a long-lived exclusive release-publisher capability.
    /// Never block scheduler/Actor threads waiting for this control
    /// lock; another publisher receives PublicationBusy immediately.
    pub fn try_publication_permit(&self)->Result<PublicationPermit<'_>,RegistryError>{
        let guard=match self.publication.try_lock(){
            Ok(guard)=>guard,
            Err(TryLockError::Poisoned(poisoned))=>poisoned.into_inner(),
            Err(TryLockError::WouldBlock)=>return Err(RegistryError::PublicationBusy),
        };
        Ok(PublicationPermit{registry:self,_guard:guard})
    }
    pub fn new(initial: CodeImage, max_versions: usize) -> Result<Self, RegistryError> {
        if max_versions == 0 { return Err(RegistryError::RetentionLimit); }
        let version = initial.version;
        Ok(Self { publication:Mutex::new(()), state: Mutex::new(RegistryState {
            active: version,
            epoch: 0,
            entries: BTreeMap::from([(version, Arc::new(initial))]),
        }), max_versions })
    }
    pub fn active(&self) -> Arc<CodeImage> {
        let state = lock(&self.state);
        Arc::clone(state.entries.get(&state.active).expect("registry active invariant"))
    }
    /// Atomically capture the active image and its publication epoch.
    /// A caller must keep BOTH values for ABA-resistant activation CAS.
    /// Read-only publication ticket with no native image Arc handoff.
    /// Useful for final health-gate checks that must not invoke guest
    /// destructors while the caller owns its own coordination mutex.
    pub fn active_ticket(&self)->(u64,u64){
        let state=lock(&self.state);
        (state.active,state.epoch)
    }
    pub fn snapshot_active(&self)->(Arc<CodeImage>,u64){
        let state=lock(&self.state);
        (Arc::clone(state.entries.get(&state.active)
            .expect("registry active invariant")),state.epoch)
    }
    pub fn pin(&self, version: u64) -> Result<Arc<CodeImage>, RegistryError> {
        lock(&self.state).entries.get(&version).cloned().ok_or(RegistryError::Unknown)
    }
    /// Fallible admission that returns the rejected image to its caller.
    /// A native image's keepalive Drop may execute guest unload callbacks,
    /// so callers coordinating an upgrade can drop it OUTSIDE their locks.
    /// Atomically stage and pin a native image. The returned pin
    /// protects preflighted code from concurrent reclaim before it
    /// becomes the active publication.
    pub fn try_stage_pinned(&self,image:CodeImage)
        ->Result<Arc<CodeImage>,(RegistryError,CodeImage)> {
        let mut state=lock(&self.state);
        if state.entries.contains_key(&image.version){
            return Err((RegistryError::Duplicate,image));
        }
        if state.entries.len()>=self.max_versions{
            return Err((RegistryError::RetentionLimit,image));
        }
        let pin=Arc::new(image);
        state.entries.insert(pin.version,Arc::clone(&pin));
        Ok(pin)
    }
    pub fn try_stage(&self, image:CodeImage)
        ->Result<(),(RegistryError,CodeImage)> {
        self.try_stage_pinned(image).map(drop)
    }
    pub fn stage(&self, image: CodeImage) -> Result<(), RegistryError> {
        self.try_stage(image).map_err(|(error,rejected)|{
            // try_stage released its registry lock before user-provided
            // keepalive / native destructor code is allowed to run.
            // Rejected native images may own DLL/FFI teardown hooks.
            // A panic here must not escape the registry admission API.
            isolate_native_drop(||drop(rejected));
            error
        })
    }
    /// Fallible nonblocking single-shot publication. During a managed
    /// release, PublicationBusy prevents competing direct publishers.
    pub fn activate(&self, version: u64) -> Result<Arc<CodeImage>, RegistryError> {
        let _permit=self.try_publication_permit()?;
        self.activate_inner(version)
    }
    fn activate_inner(&self,version:u64)->Result<Arc<CodeImage>,RegistryError>{
        let mut state = lock(&self.state);
        let next=state.entries.get(&version).cloned().ok_or(RegistryError::Unknown)?;
        let epoch=state.epoch.checked_add(1).ok_or(RegistryError::EpochExhausted)?;
        state.epoch=epoch;
        state.active=version;
        Ok(next)
    }
    /// Compare-and-activate under ONE registry mutex. Callers coordinating
    /// hot upgrades must use this rather than a separate active()/activate()
    /// pair, otherwise a concurrent publisher can be overwritten.
    /// The returned Arc pins the new native code across caller handoff.
    pub fn activate_if_active(
        &self, expected_active: u64, version: u64,
    ) -> Result<Arc<CodeImage>, RegistryError> {
        let _permit=self.try_publication_permit()?;
        let mut state = lock(&self.state);
        if state.active != expected_active { return Err(RegistryError::ActiveChanged); }
        let next = state.entries.get(&version).cloned().ok_or(RegistryError::Unknown)?;
        state.epoch=state.epoch.checked_add(1).ok_or(RegistryError::EpochExhausted)?;
        state.active = version;
        Ok(next)
    }
    /// Compare active version AND epoch under one registry lock.
    /// Returns the new epoch on successful activation. Use this for
    /// coordinating staged releases and rollback across publishers.
    pub fn activate_if_snapshot(&self,expected_active:u64,expected_epoch:u64,
        version:u64)->Result<(Arc<CodeImage>,u64),RegistryError>{
        let _permit=self.try_publication_permit()?;
        self.activate_if_snapshot_inner(expected_active,expected_epoch,version)
    }
    fn activate_if_snapshot_inner(&self,expected_active:u64,expected_epoch:u64,
        version:u64)->Result<(Arc<CodeImage>,u64),RegistryError>{
        let mut state=lock(&self.state);
        if state.active!=expected_active || state.epoch!=expected_epoch{
            return Err(RegistryError::ActiveChanged);
        }
        let image=state.entries.get(&version).cloned().ok_or(RegistryError::Unknown)?;
        let epoch=state.epoch.checked_add(1).ok_or(RegistryError::EpochExhausted)?;
        state.active=version;
        state.epoch=epoch;
        Ok((image,epoch))
    }
    /// Retire one inactive, unpinned image. This is useful after a
    /// release was rejected, without unloading unrelated old versions.
    /// Returns false when the image is active, still pinned or unknown.
    /// Native DLL/SO destructors run AFTER releasing the registry mutex.
    pub fn retire_if_unpinned(&self, version:u64)->bool {
        let retired={
            let mut state=lock(&self.state);
            if state.active==version { return false; }
            match state.entries.get(&version){
                Some(image) if Arc::strong_count(image)==1=>state.entries.remove(&version),
                _=>None,
            }
        };
        let removed=retired.is_some();
        if let Some(image)=retired{
            dispose_retired_image(image);
        }
        removed
    }
    /// Reclaims only images whose sole remaining reference is the registry.
    /// This DOES NOT prove safety for untracked native callbacks or raw FFI
    /// pointers: callers must register all native work as pinned handles.
    pub fn reclaim(&self) -> Vec<u64> {
        let mut state = lock(&self.state);
        let active = state.active;
        let removable: Vec<u64> = state.entries.iter()
            .filter(|(id, image)| **id != active && Arc::strong_count(image) == 1)
            .map(|(id, _)| *id).collect();
        let retired: Vec<Arc<CodeImage>> = removable.iter()
            .filter_map(|id| state.entries.remove(id)).collect();
        drop(state);
        // CodeImage::keepalive can own native DLL handles or guest-owned
        // finalizers. Dropping its last Arc under the registry mutex
        // could deadlock if an unload callback re-enters the registry.
        for image in retired{
            dispose_retired_image(image);
        }
        removable
    }
    pub fn blocking_guards(&self) -> Vec<(u64, usize)> {
        let state = lock(&self.state);
        state.entries.iter().filter(|(id, _)| **id != state.active)
            .map(|(id, image)| (*id, Arc::strong_count(image).saturating_sub(1))).collect()
    }
    pub fn versions(&self) -> Vec<u64> {
        lock(&self.state).entries.keys().copied().collect()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn image(v: u64) -> CodeImage { CodeImage::new(v, [v as u8; 32], 1, ()) }
    #[test]
    fn reclaim_continues_after_native_image_destructor_panics(){
        use std::sync::atomic::{AtomicUsize,Ordering};
        struct FaultyNative(Arc<AtomicUsize>,bool);
        impl Drop for FaultyNative{
            fn drop(&mut self){
                self.0.fetch_add(1,Ordering::SeqCst);
                if self.1{panic!("native keepalive unload failure");}
            }
        }
        let destroyed=Arc::new(AtomicUsize::new(0));
        let registry=CodeRegistry::new(
            CodeImage::new(1,[1;32],1,FaultyNative(Arc::clone(&destroyed),true)),
            5
        ).unwrap();
        for version in 2u64..=4{
            registry.stage(CodeImage::new(
                version,[version as u8;32],1,
                FaultyNative(Arc::clone(&destroyed),version==3)
            )).unwrap();
        }
        drop(registry.activate(4).unwrap());
        assert_eq!(registry.reclaim(),vec![1,2,3]);
        assert_eq!(registry.versions(),vec![4]);
        assert_eq!(destroyed.load(Ordering::SeqCst),3,
            "a panicking native Drop must not strand later image cleanup");
        assert_eq!(registry.reclaim(),Vec::<u64>::new());
    }
    #[test]
    fn stage_rejection_contains_panicking_native_destructor(){
        use std::sync::atomic::{AtomicUsize,Ordering};
        struct PanicOnDrop(Arc<AtomicUsize>);
        impl Drop for PanicOnDrop{
            fn drop(&mut self){
                self.0.fetch_add(1,Ordering::SeqCst);
                panic!("rejected native image unload");
            }
        }
        let calls=Arc::new(AtomicUsize::new(0));
        let registry=CodeRegistry::new(image(1),2).unwrap();
        // A duplicate version is refused without retaining the image.
        assert_eq!(registry.stage(CodeImage::new(
            1,[8;32],1,PanicOnDrop(Arc::clone(&calls))
        )),Err(RegistryError::Duplicate));
        assert_eq!(calls.load(Ordering::SeqCst),1);
        assert_eq!(registry.active_ticket(),(1,0));
        // A full staging limit must also contain an untrusted Drop.
        registry.stage(image(2)).unwrap();
        assert_eq!(registry.stage(CodeImage::new(
            3,[3;32],1,PanicOnDrop(Arc::clone(&calls))
        )),Err(RegistryError::RetentionLimit));
        assert_eq!(calls.load(Ordering::SeqCst),2);
        assert_eq!(registry.versions(),vec![1,2]);
    }
    #[test]
    fn retire_if_unpinned_reports_success_even_if_native_drop_panics(){
        use std::sync::atomic::{AtomicUsize,Ordering};
        struct BadUnload(Arc<AtomicUsize>);
        impl Drop for BadUnload{
            fn drop(&mut self){
                self.0.fetch_add(1,Ordering::SeqCst);
                panic!("DLL detach callback failure");
            }
        }
        let released=Arc::new(AtomicUsize::new(0));
        let registry=CodeRegistry::new(image(1),3).unwrap();
        registry.stage(CodeImage::new(
            2,[2;32],1,BadUnload(Arc::clone(&released))
        )).unwrap();
        assert!(registry.retire_if_unpinned(2));
        assert_eq!(released.load(Ordering::SeqCst),1);
        assert_eq!(registry.versions(),vec![1]);
        assert!(!registry.retire_if_unpinned(2));
    }
    #[test]
    fn reclaim_native_image_destructor_may_reenter_code_registry() {
        struct Reenter(Arc<Mutex<Option<std::sync::Weak<CodeRegistry>>>>);
        impl Drop for Reenter {
            fn drop(&mut self) {
                let weak=self.0.lock().unwrap().clone().unwrap();
                if let Some(registry)=weak.upgrade() {
                    assert_eq!(registry.versions(),vec![2]);
                }
            }
        }
        let link=Arc::new(Mutex::new(None));
        let registry=Arc::new(CodeRegistry::new(
            CodeImage::new(1,[1u8;32],1,Reenter(Arc::clone(&link))),2
        ).unwrap());
        *link.lock().unwrap()=Some(Arc::downgrade(&registry));
        registry.stage(image(2)).unwrap();
        drop(registry.activate(2).unwrap());
        assert_eq!(registry.reclaim(),vec![1]);
    }
    #[test]
    fn exclusive_publisher_blocks_all_unguarded_activation_variants(){
        let registry=CodeRegistry::new(image(1),3).unwrap();
        registry.stage(image(2)).unwrap();
        let lease=registry.try_publication_permit().unwrap();
        assert!(matches!(registry.try_publication_permit(),
            Err(RegistryError::PublicationBusy)));
        assert!(matches!(registry.activate(2),
            Err(RegistryError::PublicationBusy)));
        assert!(matches!(registry.activate_if_active(1,2),
            Err(RegistryError::PublicationBusy)));
        assert!(matches!(registry.activate_if_snapshot(1,0,2),
            Err(RegistryError::PublicationBusy)));
        assert_eq!(registry.active_ticket(),(1,0));
        assert_eq!(lease.activate_if_snapshot(1,0,2).unwrap().1,1);
        assert_eq!(registry.active_ticket(),(2,1));
        drop(lease);
        drop(registry.activate(1).unwrap());
        assert_eq!(registry.active_ticket(),(1,2));
    }
    #[test]
    fn publication_permit_fences_concurrent_writers_without_blocking_readers(){
        use std::sync::mpsc;
        use std::thread;
        let registry=Arc::new(CodeRegistry::new(image(1),3).unwrap());
        registry.stage(image(2)).unwrap();
        let lease=registry.try_publication_permit().unwrap();
        let (tx,rx)=mpsc::channel();
        let concurrent=Arc::clone(&registry);
        let worker=thread::spawn(move||{
            tx.send((concurrent.active_ticket(),
                concurrent.activate(2).err())).unwrap();
        });
        let (ticket,rejection)=rx.recv().unwrap();
        assert_eq!(ticket,(1,0));
        assert_eq!(rejection,Some(RegistryError::PublicationBusy));
        worker.join().unwrap();
        assert_eq!(registry.active_ticket(),(1,0));
        drop(lease);
        drop(registry.activate(2).unwrap());
        assert_eq!(registry.active_ticket(),(2,1));
    }
    #[test]
    fn exhausted_publication_epoch_does_not_mutate_active_default(){
        let registry=CodeRegistry::new(image(1),2).unwrap();
        registry.stage(image(2)).unwrap();
        lock(&registry.state).epoch=u64::MAX;
        assert!(matches!(registry.activate(2),
            Err(RegistryError::EpochExhausted)));
        assert!(matches!(registry.activate_if_snapshot(1,u64::MAX,2),
            Err(RegistryError::EpochExhausted)));
        assert!(matches!(registry.activate_if_active(1,2),
            Err(RegistryError::EpochExhausted)));
        let (image,epoch)=registry.snapshot_active();
        assert_eq!(image.version,1);
        assert_eq!(epoch,u64::MAX);
    }
    #[test]
    fn publication_epoch_detects_aba_even_when_active_version_matches(){
        let registry=CodeRegistry::new(image(1),3).unwrap();
        registry.stage(image(2)).unwrap();
        registry.stage(image(3)).unwrap();
        let (initial,epoch)=registry.snapshot_active();
        assert_eq!((initial.version,epoch),(1,0));
        drop(registry.activate(2).unwrap());
        drop(registry.activate(1).unwrap());
        assert!(matches!(
            registry.activate_if_snapshot(initial.version,epoch,3),
            Err(RegistryError::ActiveChanged)
        ));
        let (current,latest)=registry.snapshot_active();
        assert_eq!(current.version,1);
        assert_eq!(latest,2);
        let (third,new_epoch)=registry.activate_if_snapshot(1,latest,3).unwrap();
        assert_eq!(third.version,3);
        assert_eq!(new_epoch,3);
    }
    #[test]
    fn compare_and_activate_never_overwrites_a_newer_default() {
        let registry = CodeRegistry::new(image(1), 3).unwrap();
        registry.stage(image(2)).unwrap();
        registry.stage(image(3)).unwrap();
        let old = registry.active();
        drop(registry.activate_if_active(1, 2).unwrap());
        assert!(matches!(registry.activate_if_active(old.version, 3),
            Err(RegistryError::ActiveChanged)));
        assert_eq!(registry.active().version, 2);
        drop(registry.activate_if_active(2, 3).unwrap());
        assert_eq!(registry.active().version, 3);
    }
    #[test]
    fn staged_native_image_cannot_be_retired_until_preflight_pin_is_released(){
        let registry=CodeRegistry::new(image(1),2).unwrap();
        let pin=registry.try_stage_pinned(image(2)).unwrap();
        assert_eq!(pin.version,2);
        assert!(!registry.retire_if_unpinned(2));
        assert_eq!(registry.versions(),vec![1,2]);
        drop(pin);
        assert!(registry.retire_if_unpinned(2));
        assert_eq!(registry.versions(),vec![1]);
    }
    #[test]
    fn failed_stage_returns_native_keepalive_without_dropping_under_registry_lock(){
        struct Reenter(Arc<std::sync::Weak<CodeRegistry>>);
        impl Drop for Reenter{
            fn drop(&mut self){
                if let Some(registry)=self.0.upgrade(){
                    assert_eq!(registry.versions(),vec![1]);
                }
            }
        }
        let registry=Arc::new(CodeRegistry::new(image(1),1).unwrap());
        let rejected=CodeImage::new(2,[2;32],1,
            Reenter(Arc::new(Arc::downgrade(&registry))));
        let (error,rejected)=registry.try_stage(rejected).unwrap_err();
        assert_eq!(error,RegistryError::RetentionLimit);
        assert_eq!(registry.versions(),vec![1]);
        drop(rejected); // destructor may safely reenter registry
        assert_eq!(registry.versions(),vec![1]);
    }
    #[test]
    fn retire_specific_version_obeys_pins_and_unloads_outside_registry_mutex() {
        struct Reenter(Arc<Mutex<Option<std::sync::Weak<CodeRegistry>>>>);
        impl Drop for Reenter {
            fn drop(&mut self){
                let weak=self.0.lock().unwrap().clone().unwrap();
                if let Some(registry)=weak.upgrade(){
                    assert_eq!(registry.versions(),vec![1]);
                }
            }
        }
        let link=Arc::new(Mutex::new(None));
        let registry=Arc::new(CodeRegistry::new(image(1),2).unwrap());
        *link.lock().unwrap()=Some(Arc::downgrade(&registry));
        registry.stage(CodeImage::new(2,[2;32],2,Reenter(link))).unwrap();
        let guard=registry.pin(2).unwrap();
        assert!(!registry.retire_if_unpinned(2));
        assert!(!registry.retire_if_unpinned(1));
        drop(guard);
        assert!(registry.retire_if_unpinned(2));
        assert!(!registry.retire_if_unpinned(2));
        assert_eq!(registry.versions(),vec![1]);
    }
    #[test]
    fn active_and_execution_guards() {
        let registry = CodeRegistry::new(image(1), 2).unwrap();
        let guard = registry.active();
        registry.stage(image(2)).unwrap();
        registry.activate(2).unwrap();
        assert_eq!(registry.reclaim(), vec![]);
        drop(guard);
        assert_eq!(registry.reclaim(), vec![1]);
    }
}

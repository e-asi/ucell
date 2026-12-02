//! Opt-in, process-wide ownership ledger. DLLs call the host observer; their
//! tables are never mistaken for independent heaps. No production feature uses it.
use std::collections::{BTreeMap, HashMap};
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

pub type Observer = unsafe extern "C" fn(u32, usize, usize, u64);
const C_ALLOC: u32 = 1;
const C_FREE: u32 = 2;
const RUST_ALLOC: u32 = 3;
const RUST_FREE: u32 = 4;
const BEGIN: u32 = 5;
const END: u32 = 6;
static OBSERVER: AtomicUsize = AtomicUsize::new(0);
static IMAGE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, Default)]
pub struct Image {
    pub retired: bool,
    pub c_bytes: usize,
    c_blocks: usize,
    pub rust_bytes: usize,
    rust_blocks: usize,
    pub c_allocated: u64,
    pub rust_allocated: u64,
    pub active: usize,
    completed: u64,
    failed: u64,
}
struct Allocation { #[cfg(test)] serial: u64, bytes: usize, image: u64, rust: bool, stack:[usize;16], frames:usize }
#[derive(Default)]
struct Ledger {
    live: HashMap<usize, Allocation>,
    images: BTreeMap<u64, Image>,
    allocated: u64,
    released: u64,
    unknown_frees: u64,
    duplicates: u64,
    invalid_scopes: u64,
}
static LEDGER: OnceLock<Mutex<Ledger>> = OnceLock::new();
fn ledger() -> std::sync::MutexGuard<'static, Ledger> {
    LEDGER.get_or_init(Default::default).lock().unwrap_or_else(|e|e.into_inner())
}
#[cfg(test)]
pub(super) fn allocation_serial(pointer: *mut c_void) -> Option<u64> {
    ledger().live.get(&(pointer as usize)).map(|entry| entry.serial)
}
impl Ledger {
    fn event(&mut self, event: u32, pointer: usize, bytes: usize, image: u64) {
        match event {
            C_ALLOC | RUST_ALLOC => {
                if self.live.contains_key(&pointer) { self.duplicates+=1;return; }
                let rust=event==RUST_ALLOC;
                self.live.insert(pointer,Allocation{#[cfg(test)] serial: self.allocated,bytes,image,rust,stack:[0;16],frames:0});
                let owner=self.images.entry(image).or_default();
                if rust { owner.rust_bytes+=bytes;owner.rust_blocks+=1;owner.rust_allocated+=bytes as u64; }
                else { owner.c_bytes+=bytes;owner.c_blocks+=1;owner.c_allocated+=bytes as u64; }
                self.allocated+=bytes as u64;
            }
            C_FREE | RUST_FREE => {
                let Some(allocation)=self.live.remove(&pointer) else { self.unknown_frees+=1;return; };
                let owner=self.images.get_mut(&allocation.image).unwrap();
                if allocation.rust { owner.rust_bytes-=allocation.bytes;owner.rust_blocks-=1; }
                else { owner.c_bytes-=allocation.bytes;owner.c_blocks-=1; }
                self.released+=allocation.bytes as u64;
            }
            BEGIN => self.images.entry(image).or_default().active+=1,
            END => {
                let owner=self.images.entry(image).or_default();
                if owner.active==0 { self.invalid_scopes+=1;return; }
                owner.active-=1;owner.completed+=1;if bytes!=0 { owner.failed+=1; }
            }
            _ => self.invalid_scopes+=1,
        }
    }
}
unsafe extern "C" fn record(event:u32,pointer:usize,bytes:usize,image:u64) {
    #[cfg(windows)]
    let (stack,frames)={
        let mut stack=[0usize;16];
        #[link(name="kernel32")]
        extern "system"{fn RtlCaptureStackBackTrace(skip:u32,count:u32,frames:*mut *mut c_void,hash:*mut u32)->u16;}
        let frames=if event==RUST_ALLOC&&bytes==64{(unsafe{RtlCaptureStackBackTrace(1,16,stack.as_mut_ptr().cast(),std::ptr::null_mut())}) as usize}else{0};
        (stack,frames)
    };
    #[cfg(not(windows))]
    let (stack,frames)=([0usize;16],0);
    let mut state=ledger();state.event(event,pointer,bytes,image);
    if frames>0{if let Some(allocation)=state.live.get_mut(&pointer){allocation.stack=stack;allocation.frames=frames;}}
}
fn notify(event:u32,pointer:usize,bytes:usize) {
    let observer=OBSERVER.load(Ordering::Acquire);
    if observer==0 { return; }
    // SAFETY: the immutable callback is installed before a DLL can execute and
    // points into its process host, which outlives every registered module.
    let observer:Observer=unsafe{std::mem::transmute(observer)};
    unsafe{observer(event,pointer,bytes,IMAGE.load(Ordering::Relaxed));}
}
/// # Safety
/// Install once, before execution. The callback must outlive this entire DLL,
/// must not unwind, and must allocate through the host rather than this DLL.
#[no_mangle]
pub unsafe extern "C" fn ucell_native_audit_v1(observer:Observer,image:u64) {
    IMAGE.store(image,Ordering::Relaxed);
    OBSERVER.store(observer as usize,Ordering::Release);
}
pub fn host_observer()->Observer {
    // All host C bridge allocation paths must join the same ledger as the DLL.
    unsafe{ucell_native_audit_v1(record,0);}
    record
}
pub fn c_allocated(pointer:*mut c_void,bytes:usize) { if !pointer.is_null(){notify(C_ALLOC,pointer as usize,bytes);} }
pub fn c_released(pointer:*mut c_void) { if !pointer.is_null(){notify(C_FREE,pointer as usize,0);} }
pub fn rust_allocated(pointer:*mut u8,bytes:usize) { if !pointer.is_null(){notify(RUST_ALLOC,pointer as usize,bytes);} }
pub fn rust_released(pointer:*mut u8) { if !pointer.is_null(){notify(RUST_FREE,pointer as usize,0);} }
pub fn scope_begin(){notify(BEGIN,0,0);}
pub fn scope_end(failed:bool){notify(END,0,usize::from(failed));}

/// Kept as the last Module field: retirement observes TLS teardown after FreeLibrary.
pub struct ImageLifetime(u64);
impl ImageLifetime {
    pub fn new(image:u64)->Self{ledger().images.entry(image).or_default();Self(image)}
    pub fn id(&self)->u64{self.0}
}
pub fn image_snapshot(image:u64)->Option<Image>{ledger().images.get(&image).cloned()}
impl Drop for ImageLifetime {
    fn drop(&mut self){ledger().images.entry(self.0).or_default().retired=true;}
}
pub fn snapshot_json()->String {
    use std::fmt::Write;
    let state=ledger();
    let mut c=0;let mut rust=0;let mut retired=0;let mut active=0;let mut retired_images=0;let mut c_allocated=0;let mut rust_allocated=0;
    let mut images=String::from("[");
    for (id,image) in &state.images {
        if images.len()>1{images.push(',');}
        c+=image.c_bytes;rust+=image.rust_bytes;active+=image.active;
        c_allocated+=image.c_allocated;rust_allocated+=image.rust_allocated;
        if image.retired{retired+=image.c_bytes+image.rust_bytes;retired_images+=1;}
        write!(images,"{{\"id\":{id},\"retired\":{},\"cBytes\":{},\"cBlocks\":{},\"rustBytes\":{},\"rustBlocks\":{},\"activeScopes\":{},\"completedScopes\":{},\"failedScopes\":{}}}",image.retired,image.c_bytes,image.c_blocks,image.rust_bytes,image.rust_blocks,image.active,image.completed,image.failed).unwrap();
    }
    images.push(']');
    let retained=state.live.values().take(16).map(|a|format!("{{\"image\":{},\"bytes\":{},\"rust\":{},\"stack\":{:?}}}",a.image,a.bytes,a.rust,&a.stack[..a.frames])).collect::<Vec<_>>().join(",");
    format!("{{\"coverage\":\"native-c-and-audited-dll-rust\",\"cLiveBytes\":{c},\"dllRustLiveBytes\":{rust},\"liveBlocks\":{},\"retiredLiveBytes\":{retired},\"retiredImages\":{retired_images},\"activeScopes\":{active},\"cAllocatedBytes\":{c_allocated},\"dllRustAllocatedBytes\":{rust_allocated},\"allocatedBytes\":{},\"releasedBytes\":{},\"unknownFrees\":{},\"duplicateAllocations\":{},\"invalidScopes\":{},\"trackingCapacity\":{},\"images\":{images},\"retained\":[{retained}]}}",state.live.len(),state.allocated,state.released,state.unknown_frees,state.duplicates,state.invalid_scopes,state.live.capacity())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cross_image_free_keeps_origin_and_retired_leaks_visible(){
        let mut state=Ledger::default();state.event(C_ALLOC,1,4096,7);state.images.get_mut(&7).unwrap().retired=true;
        assert_eq!(state.images[&7].c_bytes,4096);
        state.event(C_FREE,1,0,0);assert_eq!(state.images[&7].c_bytes,0);assert_eq!(state.allocated,state.released);
        state.event(RUST_ALLOC,2,256,8);state.event(BEGIN,0,0,8);state.event(END,0,1,8);state.event(RUST_FREE,2,0,8);
        assert_eq!(state.images[&8].failed,1);assert_eq!(state.images[&8].active,0);assert_eq!(state.unknown_frees,0);assert!(state.live.is_empty());
        state.event(C_FREE,3,0,0);assert_eq!(state.unknown_frees,1);
    }
}

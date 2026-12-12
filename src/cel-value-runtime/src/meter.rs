use super::*;
use std::{cell::RefCell,collections::{HashMap,VecDeque},mem::ManuallyDrop,sync::Arc};
type Charge=unsafe extern "C" fn(*mut c_void,u64)->u32;
type Emit=unsafe extern "C" fn(*mut c_void,*const u8,u64)->u32;
struct Meter{charge:Charge,emit:Emit,context:*mut c_void,limit:usize,used:usize,peak:usize,allocations:HashMap<usize,usize>,depth:usize,max_depth:usize,error:u32,
 heap_codecs:VecDeque<(String,Arc<heap_codec::Prepared>)>}
// begin/end is a synchronous ABI: end always takes and drops the Meter, on
// success and failure. Do not register Rust TLS destructors in unloadable DLLs:
// their per-thread destructor list otherwise survives FreeLibrary on live workers.
thread_local!{static ACTIVE:RefCell<ManuallyDrop<Option<Meter>>>=const{RefCell::new(ManuallyDrop::new(None))};}
pub(super) fn is_active()->bool{ACTIVE.with(|active|active.borrow().is_some())}
pub(super) fn heap_codec(name:&str)->Result<Arc<heap_codec::Prepared>>{
 ACTIVE.with(|active|{
  let mut active=active.borrow_mut();
  if let Some(meter)=active.as_mut(){
   if let Some((_,prepared))=meter.heap_codecs.iter().find(|(existing,_)|existing==name){
    return Ok(Arc::clone(prepared));
   }
   let prepared=heap_codec::prepared(name).map_err(|_|())?;
   // Temporary metadata belongs to this invocation and is dropped by end.
   if meter.heap_codecs.len()==8{meter.heap_codecs.pop_front();}
   meter.heap_codecs.push_back((name.to_owned(),Arc::clone(&prepared)));
   Ok(prepared)
  }else{heap_codec::prepared(name).map_err(|_|())}
 })
}
pub(super) fn charge(amount:u64)->bool{ACTIVE.with(|active|{let mut active=active.borrow_mut();let Some(m)=active.as_mut()else{return true;};if m.error!=0{return false;}
if unsafe{(m.charge)(m.context,amount)}!=0{m.error=1;false}else{true}})}
pub(super) unsafe fn allocate(size:usize)->*mut c_void{
 let allowed=ACTIVE.with(|active|{let mut a=active.borrow_mut();let Some(m)=a.as_mut()else{return true;};if m.error!=0||m.used.checked_add(size).is_none_or(|n|n>m.limit){m.error=2;false}else{true}});
 if !allowed{return ptr::null_mut();}let p=system_malloc(size);
 #[cfg(feature="native-memory-audit")]crate::audit::c_allocated(p,size);
 ACTIVE.with(|active|{if let Some(m)=active.borrow_mut().as_mut(){if p.is_null(){m.error=2;}else{m.used+=size;m.peak=m.peak.max(m.used);m.allocations.insert(p as usize,size);}}});p
}
#[inline(always)]
unsafe fn raw_release(pointer:*mut c_void){
 #[cfg(feature="native-memory-audit")]crate::audit::c_released(pointer);
 system_free(pointer);
}
pub(super) unsafe fn release(pointer:*mut c_void){ACTIVE.with(|active|{if let Some(m)=active.borrow_mut().as_mut(){if let Some(size)=m.allocations.remove(&(pointer as usize)){m.used-=size;}}});raw_release(pointer);}
pub(super) struct Scratch(usize);
pub(super) fn scratch(size:usize)->Result<Scratch>{ACTIVE.with(|active|{if let Some(m)=active.borrow_mut().as_mut(){if m.used.checked_add(size).is_none_or(|n|n>m.limit){m.error=2;return Err(());}m.used+=size;m.peak=m.peak.max(m.used);}Ok(Scratch(size))})}
impl Drop for Scratch{fn drop(&mut self){ACTIVE.with(|active|{if let Some(m)=active.borrow_mut().as_mut(){m.used-=self.0;}})}}
/// # Safety
/// Callback/context remain live and synchronous until end; one scope per thread.
#[no_mangle]pub unsafe extern "C" fn cel_native_begin_v2(charge:Charge,emit:Emit,context:*mut c_void,limit:u64,used:u64,depth:u64)->u32{
 let status=ACTIVE.with(|active|{let Ok(mut active)=active.try_borrow_mut()else{return 2;};if active.is_some()||used>limit{return 2;}**active=Some(Meter{charge,emit,context,limit:limit as usize,used:used as usize,peak:used as usize,allocations:HashMap::new(),depth:0,max_depth:depth as usize,error:0,heap_codecs:VecDeque::new()});0});
 #[cfg(feature="native-memory-audit")]if status==0{crate::audit::scope_begin();}
 status
}
/// # Safety
/// data points to length initialized bytes in the current native invocation.
#[no_mangle]pub unsafe extern "C" fn cel_native_output_v1(data:*const u8,length:u64)->bool{
 if !charge(1+length/64){return false;}
 ACTIVE.with(|active|{let Ok(mut a)=active.try_borrow_mut()else{return false;};let Some(m)=a.as_mut()else{return false;};
  let Ok(length)=usize::try_from(length)else{m.error=2;return false;};
  let Some(used)=m.used.checked_add(length).filter(|used|*used<=m.limit)else{m.error=2;return false;};
  if (m.emit)(m.context,data,length as u64)!=0{m.error=1;return false;}
  m.used=used;m.peak=m.peak.max(used);true
 })
}
#[no_mangle]pub extern "C" fn cel_native_number_v1(kind:u32,value:u64)->bool{
 let Ok(_scratch)=scratch(32)else{return false;};
 let text=match kind{0=>(value as i64).to_string(),1=>value.to_string(),2=>if value==0{"0".into()}else{"1".into()},_=>return false};
 unsafe{cel_native_output_v1(text.as_ptr(),text.len() as u64)}
}
#[no_mangle]pub extern "C" fn cel_native_tick_v1(amount:u64)->bool{charge(amount)}
#[no_mangle]pub extern "C" fn cel_native_enter_v1()->bool{ACTIVE.with(|active|{let Ok(mut active)=active.try_borrow_mut()else{return false;};let Some(m)=active.as_mut()else{return false;};if m.depth>=m.max_depth{m.error=3;false}else{m.depth+=1;true}})}
#[no_mangle]pub extern "C" fn cel_native_leave_v1(){ACTIVE.with(|active|{if let Ok(mut guard)=active.try_borrow_mut(){if let Some(m)=guard.as_mut(){m.depth=m.depth.saturating_sub(1);}}})}
#[no_mangle]pub unsafe extern "C" fn cel_native_alloc_v1(size:u64)->*mut c_void{allocate(size as usize)}
#[no_mangle]pub unsafe extern "C" fn cel_native_free_v1(pointer:*mut c_void){release(pointer)}
/// # Safety
/// peak is a writable u64; returned allocations remain owned by the caller.
#[no_mangle]pub unsafe extern "C" fn cel_native_end_v1(success:u32,peak:*mut u64)->u32{ACTIVE.with(|active|{let Ok(mut guard)=active.try_borrow_mut()else{return 4;};match guard.take(){Some(m)=>{if !peak.is_null(){*peak=m.peak as u64;}
if success==0||m.error!=0{for p in m.allocations.keys(){raw_release((*p as *mut u8).cast());}}
let error=m.error;drop(m);
#[cfg(feature="native-memory-audit")]crate::audit::scope_end(success==0||error!=0);
error},None=>4}})}

#[cfg(test)]
mod tests{
 use super::*;
 unsafe extern "C" fn charge_ok(_: *mut c_void,_:u64)->u32{0}
 unsafe extern "C" fn emit_ok(_: *mut c_void,_:*const u8,_:u64)->u32{0}
 #[test]
 fn meter_tls_has_no_drop_glue_and_clears_success_and_failure(){unsafe{
  assert!(!std::mem::needs_drop::<RefCell<ManuallyDrop<Option<Meter>>>>());
  #[cfg(feature="native-memory-audit")]let _=crate::audit::host_observer();
  assert_eq!(cel_native_begin_v2(charge_ok,emit_ok,ptr::null_mut(),4096,0,16),0);
  let name=heap_codec::name(&ValueShape::U64,false).unwrap();
  let first=heap_codec(&name).unwrap();
  assert!(Arc::ptr_eq(&first,&heap_codec(&name).unwrap()));
  // The prepared descriptor outlives the invocation on purpose: the process
  // wide cache resolves a shape once, so a bare AOT entry point never pays the
  // several microseconds of hex, JSON and schema work on every heap call.
  drop(first);
  let p=allocate(128);assert!(!p.is_null());
  #[cfg(feature="native-memory-audit")]let first_serial=crate::audit::allocation_serial(p).unwrap();
  assert_eq!(cel_native_begin_v2(charge_ok,emit_ok,ptr::null_mut(),4096,0,16),2);
  let mut peak=0;  assert_eq!(cel_native_end_v1(0,&mut peak),0);assert_eq!(peak,128);
  #[cfg(feature="native-memory-audit")]assert_ne!(crate::audit::allocation_serial(p),Some(first_serial));
  assert!(ACTIVE.with(|a|a.borrow().is_none()));
  assert_eq!(cel_native_begin_v2(charge_ok,emit_ok,ptr::null_mut(),4096,0,16),0);
  let p=allocate(256);assert!(!p.is_null());
  #[cfg(feature="native-memory-audit")]let second_serial=crate::audit::allocation_serial(p).unwrap();
  release(p);
  assert_eq!(cel_native_end_v1(1,&mut peak),0);assert!(ACTIVE.with(|a|a.borrow().is_none()));
  #[cfg(feature="native-memory-audit")]assert_ne!(crate::audit::allocation_serial(p),Some(second_serial));
 }}
}

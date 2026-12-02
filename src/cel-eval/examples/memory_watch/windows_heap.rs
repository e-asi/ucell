//! Read-only diagnostic for our permanent process/CRT heaps. Never walk an
//! arbitrary private heap obtained from GetProcessHeaps: it could be destroyed.
use std::ffi::c_void;
#[repr(C)]
#[derive(Clone,Copy)]
struct Region{committed:u32,uncommitted:u32,first:*mut c_void,last:*mut c_void}
#[repr(C)]
#[derive(Clone,Copy)]
struct Block{handle:*mut c_void,reserved:[u32;3]}
#[repr(C)]
union Details{region:Region,block:Block}
#[repr(C)]
struct Entry{data:*mut c_void,bytes:u32,overhead:u8,region:u8,flags:u16,details:Details}
#[link(name="kernel32")]
extern "system"{
 fn GetProcessHeap()->*mut c_void;
 fn GetProcessHeaps(count:u32,heaps:*mut *mut c_void)->u32;
 fn HeapLock(heap:*mut c_void)->i32;
 fn HeapUnlock(heap:*mut c_void)->i32;
 fn HeapWalk(heap:*mut c_void,entry:*mut Entry)->i32;
 fn GetLastError()->u32;
}
extern "C"{fn _get_heap_handle()->isize;}
#[derive(Default)]
struct Stats{busy:u64,free:u64,overhead:u64,region_committed:u64,entries:u64,error:u32}
unsafe fn walk(heap:*mut c_void)->Stats{
 let mut stats=Stats::default();
 if unsafe{HeapLock(heap)}==0{stats.error=unsafe{GetLastError()};return stats;}
 // No Rust allocation, formatting or callbacks while the heap is locked.
 let mut entry:Entry=unsafe{std::mem::zeroed()};
 while unsafe{HeapWalk(heap,&mut entry)}!=0{
  stats.entries+=1;
  if entry.flags&1!=0{stats.region_committed+=unsafe{entry.details.region.committed} as u64;}
  else if entry.flags&2==0{
   if entry.flags&4!=0{stats.busy+=entry.bytes as u64;}else{stats.free+=entry.bytes as u64;}
   stats.overhead+=entry.overhead as u64;
  }
 }
 let end=unsafe{GetLastError()};if end!=259{stats.error=end;}
 unsafe{HeapUnlock(heap);}
 stats
}
impl Stats{
 fn json(&self)->String{format!("{{\"busyBytes\":{},\"freeEntryBytes\":{},\"overheadBytes\":{},\"regionCommittedBytes\":{},\"entries\":{},\"error\":{}}}",self.busy,self.free,self.overhead,self.region_committed,self.entries,self.error)}
}
pub fn snapshot_json()->String{
 // PROCESS_HEAP_ENTRY is 40 bytes on the supported x64 Windows ABI.
 assert_eq!(std::mem::size_of::<Entry>(),40);
 let process=unsafe{GetProcessHeap()};let crt=unsafe{_get_heap_handle()} as *mut c_void;
 let heaps=unsafe{GetProcessHeaps(0,std::ptr::null_mut())};
 let stats=unsafe{walk(process)};
 let other=if crt!=process&&!crt.is_null(){unsafe{walk(crt)}.json()}else{"null".into()};
 format!("{{\"coverage\":\"permanent-process-and-crt-heaps\",\"heapCount\":{heaps},\"sameHeap\":{},\"process\":{},\"crt\":{other}}}",crt==process,stats.json())
}

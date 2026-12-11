//! Private owned native-value bridge. All pointer storage ends before await.
use super::*;
pub fn logical_bytes(value:&Value)->usize{match value{
 Value::Text(s)=>s.len()+24,Value::Atom(s)=>s.len()+24,Value::Bytes(s)=>s.len()+24,
 Value::Array(v)|Value::Slice(v)|Value::Record(v)=>v.iter().map(logical_bytes).sum::<usize>()+v.len()*24,
 Value::Vector{elements,capacity}=>elements.iter().map(logical_bytes).sum::<usize>()+capacity*24+24,
 Value::Map(v)=>v.iter().map(|(k,v)|logical_bytes(k)+logical_bytes(v)).sum::<usize>()+v.len()*48+24,
 Value::Some(v)|Value::Ok(v)|Value::Err(v)=>logical_bytes(v)+16,Value::Variant{payload,..}=>payload.as_ref().map_or(8,|v|logical_bytes(v)+8),_=>8,
}}
pub struct Buffer{shape:ValueShape,words:Vec<u64>,owned:bool,original:Vec<*mut c_void>}
impl Buffer{
 pub fn empty(shape:ValueShape)->std::result::Result<Self,String>{let size=shape.layout().map_err(|e|e.0)?.size;Ok(Self{shape,words:vec![0;size.div_ceil(8)],owned:false,original:vec![]})}
 pub fn encode(shape:ValueShape,value:&Value)->std::result::Result<Self,String>{
  shape.validate_value(value).map_err(|e|e.0)?;let mut buffer=Self::empty(shape)?;let mut allocations=Allocations::default();
  unsafe{super::encode(&buffer.shape,value,buffer.words.as_mut_ptr().cast(),&mut allocations).map_err(|_|"native input encoding failed")?;}
  buffer.original=std::mem::take(&mut allocations.0);buffer.owned=true;Ok(buffer)
 }
 pub fn as_ptr(&self)->*const u8{self.words.as_ptr().cast()}
 pub fn as_mut_ptr(&mut self)->*mut u8{self.words.as_mut_ptr().cast()}
 /// # Safety
 /// A successful compiler-created native entry initialized this complete
 /// layout and transferred its owned roots, even if later decoding fails.
 pub unsafe fn adopt_initialized(&mut self){self.owned=true;}
 /// # Safety
 /// A successful matching native entry has initialized the entire layout
 /// and returned one owned reference to every active heap root.
 pub unsafe fn accept(&mut self)->std::result::Result<Value,String>{
  // Ownership transfers on native success, including when bounded decoding
  // rejects a valid but oversized result. Drop must still release its roots.
  self.owned=true;
  let mut budget=Budget{bytes:max_work(),nodes:max_nodes()};
  let value=super::decode(&self.shape,self.as_ptr(),&mut budget).map_err(|_|"native result decoding failed")?;
  self.shape.validate_value(&value).map_err(|e|e.0)?;Ok(value)
 }
 /// # Safety
 /// The failed native invocation has discarded all outputs and freed its own
 /// allocation ledger; these original input blocks have no escaping aliases.
 pub unsafe fn discard_failed(&mut self){self.owned=false;for p in self.original.drain(..){super::free(p);}}
}
pub(super) enum LastHeapOwner { Plain, Snapshot }

#[inline]
pub(super) unsafe fn release_heap_ref(pointer: *mut u8) -> Option<LastHeapOwner> {
 const LAST_SNAPSHOT: u64 = heap_fast::SNAPSHOT | 1;
 if pointer.is_null() || super::is_vm_cell_handle_ptr(pointer) { return None; }
 debug_assert_eq!((pointer as usize) % std::mem::align_of::<u64>(), 0);
 let refs = std::sync::atomic::AtomicU64::from_ptr(pointer.cast::<u64>());
 match refs.try_update(
  std::sync::atomic::Ordering::AcqRel,
  std::sync::atomic::Ordering::Acquire,
  |n| (n != 0 && n != 1 && n != LAST_SNAPSHOT).then(|| n - 1),
 ) {
  Err(1) => Some(LastHeapOwner::Plain),
  Err(LAST_SNAPSHOT) => Some(LastHeapOwner::Snapshot),
  _ => None,
 }
}

pub(super) unsafe fn release(shape:&ValueShape,source:*const u8){
 match shape{
  ValueShape::HeapText|ValueShape::Atom|ValueShape::Binary|ValueShape::Vector(_)|ValueShape::Slice(_)|ValueShape::Map(_)=>{
   let pointer=ptr::read_unaligned(source.cast::<*mut u8>());
   match release_heap_ref(pointer) {
    Some(LastHeapOwner::Plain) => {}
    Some(LastHeapOwner::Snapshot) => { heap_fast::destroy(pointer); return; }
    None => return,
   }
   if let ValueShape::Map(child)=shape{
    let stride=child.layout().unwrap().size;
    if let Ok(storage)=MapStorage::read(pointer,stride){
     for i in 0..storage.used{if storage.active(i){release(child,storage.data.add(i*stride));}}
    }
   }
   if let ValueShape::Vector(child)|ValueShape::Slice(child)=shape{let stride=child.layout().unwrap().size;let len=ptr::read_unaligned(pointer.add(8).cast::<u64>()) as usize;let cap=ptr::read_unaligned(pointer.add(16).cast::<u64>()) as usize;if len<=cap&&cap.checked_mul(stride).is_some_and(|size|size<=max_work()){for i in 0..len{release(child,pointer.add(24+i*stride));}}}
   super::free(pointer.cast());
  },
  ValueShape::Struct{..}=>for slot in shape.field_slots().expect("verified struct layout"){
   let (offset,child,_)=slot.expect("verified struct field layout");
   if child.contains_heap(){release(child,source.add(offset));}
  },
  ValueShape::Option(_)|ValueShape::Result(_,_)|ValueShape::Enum{..}=>{
   let tag=if shape.tag_size()==4{ptr::read_unaligned(source.cast::<u32>())}else{u32::from(*source)};
   let variant=match shape{ValueShape::Option(_)=>if tag==0{SumVariant::None}else{SumVariant::Some},ValueShape::Result(_,_)=>if tag==0{SumVariant::Ok}else{SumVariant::Err},_=>SumVariant::Named(tag)};
   if let Ok(slot)=shape.variant_slot(variant){if let Some(child)=slot.payload{release(child,source.add(slot.payload_offset.unwrap()));}}
  },
  ValueShape::Array(child,len)=>{
   let stride=child.layout().unwrap().size;for i in 0..*len{release(child,source.add(i*stride));}
  },_=>{},
 }
}
impl Drop for Buffer{fn drop(&mut self){if self.owned{unsafe{release(&self.shape,self.as_ptr());}}}}

const INLINE_WORDS:usize=8;
enum Storage{
 Inline([u64;INLINE_WORDS]),
 Heap(Vec<u64>),
}
impl Storage{
 #[inline]
 fn zeroed(size:usize)->Self{
  let words=size.div_ceil(8);
  if words<=INLINE_WORDS{Self::Inline([0;INLINE_WORDS])}else{Self::Heap(vec![0;words])}
 }
 #[inline]
 fn as_ptr(&self)->*const u8{
  match self{Self::Inline(a)=>a.as_ptr().cast(),Self::Heap(v)=>v.as_ptr().cast()}
 }
 #[inline]
 fn as_mut_ptr(&mut self)->*mut u8{
  match self{Self::Inline(a)=>a.as_mut_ptr().cast(),Self::Heap(v)=>v.as_mut_ptr().cast()}
 }
}
/// Borrowed-shape, small-buffer-optimized native value bridge for hot
/// checkpoint boundaries. Avoids cloning `ValueShape` trees and avoids heap
/// allocation for values up to 64 bytes (all scalars, pointers, small records).
pub struct BorrowedBuffer<'a>{
 shape:&'a ValueShape,
 storage:Storage,
 owned:bool,
 original:Vec<*mut c_void>,
}
impl<'a> BorrowedBuffer<'a>{
 #[inline]
 pub fn empty_with_size(shape:&'a ValueShape,size:usize)->Self{
  Self{shape,storage:Storage::zeroed(size),owned:false,original:Vec::new()}
 }
 #[inline]
 pub fn encode_with_size(shape:&'a ValueShape,size:usize,value:&Value)->std::result::Result<Self,String>{
  match (shape,value){
   (ValueShape::I64,Value::I64(n))=>{
    let mut words=[0u64;INLINE_WORDS];words[0]=*n as u64;
    return Ok(Self{shape,storage:Storage::Inline(words),owned:false,original:Vec::new()});
   }
   (ValueShape::U64,Value::U64(n))=>{
    let mut words = [0u64; INLINE_WORDS]; words[0] = *n;
    return Ok(Self{shape,storage:Storage::Inline(words),owned:false,original:Vec::new()});
   }
   (ValueShape::Bool,Value::Bool(b))=>{
    let mut words=[0u64;INLINE_WORDS];words[0]=u64::from(*b);
    return Ok(Self{shape,storage:Storage::Inline(words),owned:false,original:Vec::new()});
   }
   _=>{}
  }
  shape.validate_value(value).map_err(|e|e.0)?;
  let required=shape.layout().map_err(|e|e.0)?.size;
  if size<required{return Err("native input buffer too small".into());}
  let mut buffer=Self::empty_with_size(shape,size);
  let mut allocations=Allocations::default();
  unsafe{super::encode(buffer.shape,value,buffer.as_mut_ptr(),&mut allocations).map_err(|_|"native input encoding failed")?;}
  buffer.original=std::mem::take(&mut allocations.0);
  buffer.owned=true;
  Ok(buffer)
 }
 #[inline]
 pub fn as_ptr(&self)->*const u8{self.storage.as_ptr()}
 #[inline]
 pub fn as_mut_ptr(&mut self)->*mut u8{self.storage.as_mut_ptr()}
 /// # Safety
 /// Same contract as `Buffer::adopt_initialized`.
 #[inline]
 pub unsafe fn adopt_initialized(&mut self){
  if !matches!(self.shape,ValueShape::I64|ValueShape::U64|ValueShape::Bool){self.owned=true;}
 }
 /// # Safety
 /// Same contract as `Buffer::accept`.
 #[inline]
 pub unsafe fn accept(&mut self)->std::result::Result<Value,String>{
  match self.shape{
   ValueShape::I64=>return Ok(Value::I64(ptr::read_unaligned(self.as_ptr().cast()))),
   ValueShape::U64=>return Ok(Value::U64(ptr::read_unaligned(self.as_ptr().cast()))),
   ValueShape::Bool=>return match *self.as_ptr(){0=>Ok(Value::Bool(false)),1=>Ok(Value::Bool(true)),_=>Err("native result decoding failed".into())},
   _=>{}
  }
  self.owned=true;
  let mut budget=Budget{bytes:max_work(),nodes:max_nodes()};
  let value=super::decode(self.shape,self.as_ptr(),&mut budget).map_err(|_|"native result decoding failed")?;
  self.shape.validate_value(&value).map_err(|e|e.0)?;
  Ok(value)
 }
 /// # Safety
 /// Same contract as `Buffer::discard_failed`.
 #[inline]
 pub unsafe fn discard_failed(&mut self){
  self.owned=false;
  for p in self.original.drain(..){super::free(p);}
 }
}
impl Drop for BorrowedBuffer<'_>{
 #[inline]
 fn drop(&mut self){
  if self.owned{unsafe{release(self.shape,self.as_ptr());}}
 }
}

#[cfg(test)]mod tests{
 use super::*;
 #[test]
 fn native_owned_bridge_decodes_indexed_map_holes_in_insertion_order(){
  let shape=ValueShape::parse(&celc_parser::Type{
   name:"Map".into(),
   arguments:["i64","String"].map(|name|celc_parser::Type{name:name.into(),arguments:vec![]}).into(),
  }).unwrap();
  let mut buffer=Buffer::empty(shape.clone()).unwrap();
  let mut allocations=Allocations::default();
  let entry=shape.sequence_element().unwrap();
  let stride=entry.layout().unwrap().size;
  let cap=32usize;
  unsafe{
   let bytes=cap*stride+cap*8+cap*5;
   let pointer=allocations.buffer(bytes,bytes,1).unwrap();
   ptr::write_unaligned(pointer.add(8).cast::<u64>(),2);
   ptr::write_unaligned(pointer.add(16).cast::<u64>(),(4u64<<32)|cap as u64);
   let rows=[(3,"first"),(1,"last")];
   for (position,(key,text)) in [0,2].into_iter().zip(rows){
    let value=Value::Record(vec![Value::I64(key),Value::Text(text.into())]);
    super::encode(entry,&value,pointer.add(24+position*stride),&mut allocations).unwrap();
    *pointer.add(24+cap*stride+cap*12+position)=1;
   }
   ptr::write_unaligned(buffer.as_mut_ptr().cast::<*mut u8>(),pointer);
   buffer.original=std::mem::take(&mut allocations.0);
   let decoded=buffer.accept().unwrap();
   let expected=Value::Map(rows.into_iter().map(|(key,text)|(Value::I64(key),Value::Text(text.into()))).collect());
   assert_eq!(decoded,expected);
  }
 }
 #[test]fn native_owned_bridge_roundtrips_large_heap_slice_and_rejects_null(){
  let pair=ValueShape::Struct{name:"Pair".into(),fields:vec![("left".into(),ValueShape::U64),("right".into(),ValueShape::U64)]};
  let shape=ValueShape::Slice(Box::new(pair));
  let mut empty=Buffer::empty(shape.clone()).unwrap();
  assert!(unsafe{empty.accept()}.is_err());
  let items=(0..64u64).map(|i|Value::Record(vec![Value::U64(i),Value::U64(i+1)])).collect();
  let value=Value::Slice(items);
  let mut buffer=Buffer::encode(shape,&value).unwrap();
  assert_eq!(unsafe{buffer.accept().unwrap()},value);
 }
 #[test]
 fn native_atom_bridge_retains_name_abi_and_local_identity(){
  let value=Value::atom("状态").unwrap();
  let Value::Atom(id)=value else{unreachable!()};
  let mut buffer=Buffer::encode(ValueShape::Atom,&Value::Atom(id)).unwrap();
  // Native-image boundaries still carry owned name buffers, never a raw
  // host table index: independent static runtimes cannot share ID spaces.
  unsafe{
   let pointer=ptr::read_unaligned(buffer.as_ptr().cast::<*const u8>());
   assert!(!pointer.is_null());
   assert_eq!(ptr::read_unaligned(pointer.add(8).cast::<u64>()),6);
   assert_eq!(slice::from_raw_parts(pointer.add(24),6),"状态".as_bytes());
   assert_eq!(buffer.accept().unwrap(),Value::Atom(id));
  }
 }
 #[test]fn native_owned_bridge_nested_heap_values_and_tagged_layouts_roundtrip(){
  let json=ValueShape::parse(&celc_parser::Type{name:"Json".into(),arguments:vec![]}).unwrap();
  let shape=ValueShape::Option(Box::new(ValueShape::Vector(Box::new(json))));
  let value=Value::Some(Box::new(Value::Vector{elements:vec![Value::Record(vec![Value::Text("{\"message\":\"你好\"}".into())])].into(),capacity:4}));
  let mut buffer=Buffer::encode(shape,&value).unwrap();assert_eq!(unsafe{buffer.accept().unwrap()},value);
 }
}

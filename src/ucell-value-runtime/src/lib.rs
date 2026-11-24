//! Private, same-image native value ABI. This executes bounded codec primitives,
//! never MIR. Borrowed arguments use the LLVM layout planner; returned allocations
//! use the same C allocator and 24-byte header as the LLVM ownership helpers.
use std::{ffi::c_void, ptr, slice};
use ucellc_mir::{codecs, heap_codec, sum_layout::{Value, ValueShape, SumVariant, MAX_ATOM_BYTES}};

extern "C" { #[link_name="malloc"] fn system_malloc(size: usize) -> *mut c_void; #[link_name="free"] fn system_free(pointer: *mut c_void); }
unsafe fn malloc(size:usize)->*mut c_void{meter::allocate(size)}
unsafe fn free(pointer:*mut c_void){
 // The experimental reference blob stays owned by its cell for the process
 // lifetime; compiled code may still retire its own handle for it.
 if heap_fast::enabled()&&heap_fast::owns(pointer){return;}
 meter::release(pointer)
}
pub mod native;
mod meter;
#[cfg(feature="native-memory-audit")]
pub mod audit;
type Result<T> = std::result::Result<T, ()>;
const MAX_WORK: usize = 16 * 1024 * 1024;
struct Budget { bytes: usize, nodes: usize }
impl Budget {
    fn take(&mut self, bytes: usize) -> Result<()> {
        self.bytes = self.bytes.checked_sub(bytes).ok_or(())?;
        self.nodes = self.nodes.checked_sub(1).ok_or(())?;
        Ok(())
    }
}
// VM cell handles carry bit 63 (`heap_codec::CELL_HANDLE_TAG`), which is
// disjoint from user-mode native pointers (C7). Reject them before any
// pointer dereference at the C ABI / FFI boundary.
#[inline]
fn is_vm_cell_handle_ptr(pointer: *const u8) -> bool {
    ((pointer as usize as u64) & (1u64 << 63)) != 0
}
// All reads below require a live compiler-created allocation. Header validation
// bounds work; it does not turn arbitrary foreign pointers into a safe ABI.
unsafe fn header(source: *const u8, stride: usize, budget: &mut Budget) -> Result<(*const u8, usize)> {
    let pointer = ptr::read_unaligned(source.cast::<*const u8>());
    if pointer.is_null() || is_vm_cell_handle_ptr(pointer) { return Err(()); }
    let refs = ptr::read_unaligned(pointer.cast::<u64>());
    let len = usize::try_from(ptr::read_unaligned(pointer.add(8).cast::<u64>())).map_err(|_| ())?;
    let cap = usize::try_from(ptr::read_unaligned(pointer.add(16).cast::<u64>())).map_err(|_| ())?;
    if refs == 0 || len > cap || cap.checked_mul(stride).ok_or(())? > MAX_WORK { return Err(()); }
    budget.take(len.checked_mul(stride).ok_or(())?)?;
    Ok((pointer.add(24), len))
}
// The AOT Map extension keeps the original entry offset. Dense buffers from
// the host bridge and signed profiles carry zero high bits in the capacity.
struct MapStorage {
    data: *const u8,
    len: usize,
    used: usize,
    flags: Option<*const u8>,
}

impl MapStorage {
    unsafe fn read(pointer: *const u8, stride: usize) -> Result<Self> {
        let len = usize::try_from(ptr::read_unaligned(pointer.add(8).cast::<u64>())).map_err(|_| ())?;
        let header = ptr::read_unaligned(pointer.add(16).cast::<u64>());
        let cap = (header as u32) as usize;
        let mark = (header >> 32) as usize;
        let used = if mark == 0 { len } else { mark - 1 };
        let bytes = cap.checked_mul(stride).filter(|&bytes| bytes <= MAX_WORK).ok_or(())?;
        if len > used || used > cap || cap > ucellc_mir::sum_layout::MAX_VECTOR_ITEMS {
            return Err(());
        }
        let data = pointer.add(24);
        let flags = (mark != 0).then(|| {
            let bucket_bytes = if cap == 0 { 0 } else { cap.next_power_of_two() * 8 };
            data.add(bytes + bucket_bytes + cap * 4)
        });
        Ok(Self { data, len, used, flags })
    }

    unsafe fn active(&self, position: usize) -> bool {
        self.flags.is_none_or(|flags| *flags.add(position) != 0)
    }
}

unsafe fn decode(shape: &ValueShape, source: *const u8, budget: &mut Budget) -> Result<Value> {
    budget.take(0)?;
    Ok(match shape {
        ValueShape::I64 => Value::I64(ptr::read_unaligned(source.cast())),
        ValueShape::U64 => Value::U64(ptr::read_unaligned(source.cast())),
        ValueShape::Narrow(kind) => shape.decode(slice::from_raw_parts(source, (kind.bits()/8) as usize)).map_err(|_| ())?,
        ValueShape::Float(kind) => shape.decode(slice::from_raw_parts(source, (kind.bits()/8) as usize)).map_err(|_| ())?,
        ValueShape::Wide(_) => shape.decode(slice::from_raw_parts(source, 16)).map_err(|_| ())?,
        ValueShape::Char => shape.decode(slice::from_raw_parts(source, 4)).map_err(|_| ())?,
        ValueShape::Bool => match *source { 0 => Value::Bool(false), 1 => Value::Bool(true), _ => return Err(()) },
        ValueShape::HeapText | ValueShape::Atom | ValueShape::Binary => {
            let (data, len) = header(source, 1, budget)?;
            if len > MAX_WORK || *shape == ValueShape::Atom && len > MAX_ATOM_BYTES { return Err(()); }
            let bytes = slice::from_raw_parts(data, len);
            if matches!(shape, ValueShape::Binary) {
                if let Some(materialized) = heap_fast::try_materialize(bytes, budget)? {
                    Value::Bytes(materialized)
                } else {
                    Value::Bytes(bytes.to_vec())
                }
            }
            else {
                let text = std::str::from_utf8(bytes).map_err(|_| ())?;
                if *shape == ValueShape::Atom { Value::Atom(text.into()) }
                else { Value::Text(text.to_owned()) }
            }
        }
        ValueShape::Struct { fields, .. } => {
            let mut values = Vec::with_capacity(fields.len());
            for (index, (_, child)) in fields.iter().enumerate() {
                let (offset, _) = shape.field_slot(index).map_err(|_| ())?;
                values.push(decode(child, source.add(offset), budget)?);
            }
            Value::Record(values)
        }
        ValueShape::Map(child) => {
            let pointer = ptr::read_unaligned(source.cast::<*const u8>());
            if pointer.is_null() || is_vm_cell_handle_ptr(pointer) || ptr::read_unaligned(pointer.cast::<u64>()) == 0 { return Err(()); }
            let stride = child.layout().map_err(|_| ())?.size;
            let storage = MapStorage::read(pointer, stride)?;
            if storage.len > 65536 { return Err(()); }
            budget.take(storage.used.checked_mul(stride).ok_or(())?)?;
            let mut entries = Vec::with_capacity(storage.len);
            for index in 0..storage.used {
                if !storage.active(index) { continue; }
                let Value::Record(mut fields) = decode(child, storage.data.add(index * stride), budget)? else { return Err(()); };
                if fields.len() != 2 { return Err(()); }
                let right = fields.pop().ok_or(())?;
                entries.push((fields.pop().ok_or(())?, right));
            }
            if entries.len() != storage.len { return Err(()); }
            Value::Map(entries.into())
        }
        ValueShape::Vector(child) => {
            let stride = child.layout().map_err(|_| ())?.size;
            let (data, len) = header(source, stride, budget)?;
            if len > 65536 { return Err(()); }
            let mut values = Vec::with_capacity(len);
            for index in 0..len { values.push(decode(child, data.add(index * stride), budget)?); }
            let p=ptr::read_unaligned(source.cast::<*const u8>());
            let capacity=ptr::read_unaligned(p.add(16).cast::<u64>()) as usize;
            Value::Vector { elements: values, capacity }
        }
        ValueShape::Option(_)|ValueShape::Result(_,_)|ValueShape::Enum{..}=>{
            let tag=*source;let variant=match shape{ValueShape::Option(_)=>if tag==0{SumVariant::None}else if tag==1{SumVariant::Some}else{return Err(());},ValueShape::Result(_,_)=>if tag==0{SumVariant::Ok}else if tag==1{SumVariant::Err}else{return Err(());},_=>SumVariant::Named(tag)};
            let slot=shape.variant_slot(variant).map_err(|_|())?;
            let payload=slot.payload.map(|child|decode(child,source.add(slot.payload_offset.ok_or(())?),budget).map(Box::new)).transpose()?;
            match variant{SumVariant::None=>Value::None,SumVariant::Some=>Value::Some(payload.ok_or(())?),SumVariant::Ok=>Value::Ok(payload.ok_or(())?),SumVariant::Err=>Value::Err(payload.ok_or(())?),SumVariant::Named(tag)=>Value::Variant{tag,payload}}
        }
        ValueShape::Array(child,_)|ValueShape::Slice(child)=>{
            let (data,length)=if matches!(shape,ValueShape::Slice(_)){(source.add(8),ptr::read_unaligned(source.cast::<u64>()) as usize)}else{(source,if let ValueShape::Array(_,length)=shape{*length}else{0})};
            if length>shape.sequence_capacity().map_err(|_|())?{return Err(());};let stride=child.layout().map_err(|_|())?.size;let mut values=Vec::with_capacity(length);
            for i in 0..length{values.push(decode(child,data.add(i*stride),budget)?);}
            if matches!(shape,ValueShape::Array(..)){Value::Array(values)}else{Value::Slice(values)}
        }
        ValueShape::Text=>{let length=ptr::read_unaligned(source.cast::<u64>()) as usize;if length>240{return Err(());}Value::Text(std::str::from_utf8(slice::from_raw_parts(source.add(8),length)).map_err(|_|())?.into())}
    })
}
// Until commit, this transaction owns every C allocation, including children.
// Error/unwind frees them individually; success hands their roots to LLVM.
#[derive(Default)]
struct Allocations(Vec<*mut c_void>);
impl Drop for Allocations { fn drop(&mut self) { for &p in &self.0 { unsafe { free(p); } } } }
impl Allocations {
    unsafe fn buffer(&mut self,len:usize,cap:usize,stride:usize)->Result<*mut u8>{
        self.buffer_with_storage(len,cap,cap,stride)
    }
    unsafe fn buffer_with_storage(&mut self,len:usize,cap:usize,storage:usize,stride:usize)->Result<*mut u8>{
        let size=storage.checked_mul(stride).filter(|size|*size<=MAX_WORK).ok_or(())?;
        if len>cap||cap>storage{return Err(());};let pointer=malloc(24+size).cast::<u8>();if pointer.is_null(){return Err(());}
        self.0.push(pointer.cast());ptr::write_bytes(pointer,0,24+size);
        ptr::write_unaligned(pointer.cast::<u64>(),1);ptr::write_unaligned(pointer.add(8).cast::<u64>(),len as u64);ptr::write_unaligned(pointer.add(16).cast::<u64>(),cap as u64);Ok(pointer)
    }
    unsafe fn bytes(&mut self, bytes: &[u8]) -> Result<*mut u8> {
        let pointer=self.buffer(bytes.len(),bytes.len(),1)?;
        ptr::copy_nonoverlapping(bytes.as_ptr(), pointer.add(24), bytes.len());
        Ok(pointer)
    }
}
unsafe fn encode(shape: &ValueShape, value: &Value, target: *mut u8, allocations: &mut Allocations) -> Result<()> {
    match (shape, value) {
        (ValueShape::I64, Value::I64(n)) => ptr::write_unaligned(target.cast(), *n),
        (ValueShape::U64, Value::U64(n)) => ptr::write_unaligned(target.cast(), *n),
        (ValueShape::Narrow(_) | ValueShape::Float(_) | ValueShape::Wide(_) | ValueShape::Char, value) => {
            let bytes=shape.encode(value).map_err(|_| ())?;
            ptr::copy_nonoverlapping(bytes.as_ptr(),target,bytes.len());
        }
        (ValueShape::Bool, Value::Bool(b)) => *target = u8::from(*b),
        (ValueShape::HeapText, Value::Text(text)) => ptr::write_unaligned(target.cast(), allocations.bytes(text.as_bytes())?),
        (ValueShape::Atom, Value::Atom(name)) if name.len() <= MAX_ATOM_BYTES => ptr::write_unaligned(target.cast(), allocations.bytes(name.as_bytes())?),
        (ValueShape::Binary, Value::Bytes(bytes)) => ptr::write_unaligned(target.cast(), allocations.bytes(bytes)?),
        (ValueShape::Binary, Value::Owned(handle)) => {
            let bytes = heap_codec::materialize_heap_bytes(handle.raw()).map_err(|_| ())?;
            ptr::write_unaligned(target.cast(), allocations.bytes(&bytes)?);
        }
        (ValueShape::Vector(child),Value::Vector{elements,capacity})=>{
            let stride=child.layout().map_err(|_|())?.size;
            let limit=ucellc_mir::sum_layout::MAX_VECTOR_ITEMS.min(MAX_WORK/stride.max(1));
            if *capacity>limit{return Err(());}
            // Match the same-CodeImage LLVM Vec allocator. The header still
            // exposes the requested logical capacity to readers and codecs.
            let storage=if *capacity>1{capacity.next_power_of_two().min(limit)}else{*capacity};
            let pointer=allocations.buffer_with_storage(elements.len(),*capacity,storage,stride)?;
            for(i,value)in elements.iter().enumerate(){encode(child,value,pointer.add(24+i*stride),allocations)?;}ptr::write_unaligned(target.cast(),pointer);
        }
        (ValueShape::Map(entry),Value::Map(entries))=>{
            let stride=entry.layout().map_err(|_|())?.size;let pointer=allocations.buffer(entries.len(),entries.len(),stride)?;
            for(i,(key,value))in entries.iter().enumerate(){encode(entry,&Value::Record(vec![key.clone(),value.clone()]),pointer.add(24+i*stride),allocations)?;}ptr::write_unaligned(target.cast(),pointer);
        }
        (ValueShape::Array(child,_),Value::Array(values))|(ValueShape::Slice(child),Value::Slice(values))=>{
            let offset=if matches!(shape,ValueShape::Slice(_)){ptr::write_unaligned(target.cast::<u64>(),values.len() as u64);8}else{0};let stride=child.layout().map_err(|_|())?.size;
            for(i,value)in values.iter().enumerate(){encode(child,value,target.add(offset+i*stride),allocations)?;}
        }
        (ValueShape::Text,Value::Text(text))if text.len()<=240=>{ptr::write_unaligned(target.cast::<u64>(),text.len() as u64);ptr::copy_nonoverlapping(text.as_ptr(),target.add(8),text.len());}
        (ValueShape::Enum{..},Value::Variant{tag,payload})=>{
            let slot=shape.variant_slot(SumVariant::Named(*tag)).map_err(|_|())?;*target= *tag;
            if let Some(value)=payload{encode(slot.payload.ok_or(())?,value,target.add(slot.payload_offset.ok_or(())?),allocations)?;}
        }
        (ValueShape::Struct { fields, .. }, Value::Record(values)) if fields.len() == values.len() => {
            for (index, ((_, child), value)) in fields.iter().zip(values).enumerate() {
                let (offset, _) = shape.field_slot(index).map_err(|_| ())?;
                encode(child, value, target.add(offset), allocations)?;
            }
        }
        (ValueShape::Option(_), Value::None) => *target = 0,
        (ValueShape::Option(_), Value::Some(_)) | (ValueShape::Result(_, _), Value::Ok(_) | Value::Err(_)) => {
            let (variant, payload) = match value {
                Value::Some(p) => (SumVariant::Some, p), Value::Ok(p) => (SumVariant::Ok, p),
                Value::Err(p) => (SumVariant::Err, p), _ => return Err(()),
            };
            let slot = shape.variant_slot(variant).map_err(|_| ())?;
            *target = slot.tag;
            encode(slot.payload.ok_or(())?, payload, target.add(slot.payload_offset.ok_or(())?), allocations)?;
        }
        _ => return Err(()),
    }
    Ok(())
}
unsafe fn execute(operation: u32, count: u32, inputs: *const *const u8, output: *mut u8) -> Result<()> {
    let name = *ucellc_parser::value_builtins::NAMES.get(operation as usize).ok_or(())?;
    execute_named(name,count,inputs,output)
}
unsafe fn execute_named(name:&str,count:u32,inputs:*const *const u8,output:*mut u8)->Result<()>{
    let heap = if heap_codec::is_builtin(name) {
        if !meter::charge(1+(name.len() as u64)/64) { return Err(()); }
        Some(meter::heap_codec(name)?)
    } else {
        None
    };
    let ordinary;
    let signature = if let Some(prepared) = &heap {
        prepared.signature()
    } else {
        ordinary = ucellc_mir::nested::value_intrinsic_signature(name).ok_or(())?;
        &ordinary
    };
    if count as usize != signature.parameters.len() || output.is_null() || (count > 0 && inputs.is_null()) { return Err(()); }
    let mut values = Vec::with_capacity(count as usize);
    let mut budget = Budget { bytes: MAX_WORK, nodes: 65536 };
    for (index, shape) in signature.parameters.iter().enumerate() {
        let source = *inputs.add(index);
        if source.is_null() { return Err(()); }
        values.push(decode(shape, source, &mut budget)?);
    }
    let borrowed = values.iter().collect::<Vec<_>>();
    let work=values.iter().map(native::logical_bytes).sum::<usize>();
    if !meter::charge(1+(work as u64)/64){return Err(());}
    let _scratch=meter::scratch(work.checked_mul(40).and_then(|n|n.checked_add(1024)).ok_or(())?)?;
    let value = match &heap {
        Some(prepared) => prepared.execute(&borrowed),
        None => codecs::execute(name, &borrowed),
    }.map_err(|_| ())?;
    let shape = signature.result.as_ref().ok_or(())?;
    shape.validate_value(&value).map_err(|_| ())?;
    let layout = shape.layout().map_err(|_| ())?;
    ptr::write_bytes(output, 0, layout.size);
    let mut allocations = Allocations::default();
    encode(shape, &value, output, &mut allocations)?;
    allocations.0.clear();
    Ok(())
}
/// Returns 0 on success; malformed text/JSON produces a language Err normally.
/// Nonzero is an ABI/resource failure and the caller must not consume output.
///
/// # Safety
/// Arguments point to live, immutable compiler-owned values of the operation's
/// exact shapes. Output is distinct writable storage of its planned layout.
/// This ABI is private to a compiler/runtime pair in one 64-bit CodeImage.
#[no_mangle]
pub unsafe extern "C" fn ucell_value_codec_v1(operation: u32, count: u32, inputs: *const *const u8, output: *mut u8) -> u32 {
    match std::panic::catch_unwind(|| execute(operation, count, inputs, output)) {
        Ok(Ok(())) => 0, _ => 1,
    }
}
/// Process-local lazy `Heap<T>` nodes for standalone AOT (enabled by default
/// when `!meter::is_active()`; disable with `UCELL_HEAP_FAST=0`).
///
/// Blob layout: `[24B heap header][8B "UCELFAST"][16B shape digest][size B native snapshot]`.
/// Inside one process, `heap_new` and `heap_unbox` are O(1) instead of O(L^2).
/// Whenever a lazy blob crosses `decode(ValueShape::Binary)` (equality, JSON,
/// Hex, printing, Actor boundary, checkpoint), `try_materialize` recursively
/// encodes the snapshot into bit-identical portable wire bytes.
mod heap_fast {
 use super::*;
 use std::{cell::RefCell,collections::HashMap,sync::{Arc,Mutex,OnceLock}};
 use ucellc_mir::{heap_codec,value_wire};

 const MAGIC:&[u8;8]=b"UCELFAST";
 const DIGEST_LEN:usize=16;
 const PREFIX_LEN:usize=MAGIC.len()+DIGEST_LEN;
 /// AOT heap object header: refcount, byte length, byte capacity.
 const HEADER:usize=24;

 enum RetainOp{
  Ptr(usize),
  TaggedPtr{tag_offset:usize,expected_tag:u8,ptr_offset:usize},
 }

 fn collect_retain_ops(shape:&ValueShape,base:usize,tag_guard:Option<(usize,u8)>,out:&mut Vec<RetainOp>)->bool{
  match shape{
   ValueShape::HeapText|ValueShape::Atom|ValueShape::Binary|ValueShape::Vector(_)|ValueShape::Map(_)=>{
    match tag_guard{
     None=>out.push(RetainOp::Ptr(base)),
     Some((tag_offset,expected_tag))=>out.push(RetainOp::TaggedPtr{tag_offset,expected_tag,ptr_offset:base}),
    }
    true
   }
   ValueShape::I64|ValueShape::U64|ValueShape::Narrow(_)|ValueShape::Float(_)|ValueShape::Wide(_)|ValueShape::Char|ValueShape::Bool|ValueShape::Text|ValueShape::Slice(_)=>true,
   ValueShape::Array(inner,count)=>{
    let Ok(layout)=inner.layout() else{return false;};
    for i in 0..*count{
     if !collect_retain_ops(inner,base+i*layout.size,tag_guard,out){return false;}
    }
    true
   }
   ValueShape::Struct{fields,..}=>{
    for (idx,(_,child)) in fields.iter().enumerate(){
     let Ok((offset,_))=shape.field_slot(idx) else{return false;};
     if !collect_retain_ops(child,base+offset,tag_guard,out){return false;}
    }
    true
   }
   ValueShape::Option(inner)=>{
    if tag_guard.is_some(){return false;}
    let Ok(slot)=shape.variant_slot(SumVariant::Some) else{return false;};
    let Some(off)=slot.payload_offset else{return true;};
    collect_retain_ops(inner,base+off,Some((base,1)),out)
   }
   ValueShape::Result(ok,err)=>{
    if tag_guard.is_some(){return false;}
    if let Ok(slot)=shape.variant_slot(SumVariant::Ok){
     if let Some(off)=slot.payload_offset{
      if !collect_retain_ops(ok,base+off,Some((base,0)),out){return false;}
     }
    }
    if let Ok(slot)=shape.variant_slot(SumVariant::Err){
     if let Some(off)=slot.payload_offset{
      if !collect_retain_ops(err,base+off,Some((base,1)),out){return false;}
     }
    }
    true
   }
   ValueShape::Enum{variants,..}=>{
    if tag_guard.is_some(){return false;}
    for (tag,payload) in variants.iter().enumerate(){
     if let Some(inner)=&payload.1{
      let Ok(slot)=shape.variant_slot(SumVariant::Named(tag as u8)) else{return false;};
      if let Some(off)=slot.payload_offset{
       if !collect_retain_ops(inner,base+off,Some((base,tag as u8)),out){return false;}
      }
     }
    }
    true
   }
  }
 }

 #[inline(always)]
 unsafe fn retain_ptr(data:*const u8){
  let p=ptr::read_unaligned(data.cast::<*mut u8>());
  if !p.is_null()&&!is_vm_cell_handle_ptr(p){
   let rc=ptr::read_unaligned(p.cast::<u64>());
   if rc>0&&rc<u64::MAX{
    ptr::write_unaligned(p.cast::<u64>(),rc+1);
   }
  }
 }

 #[inline(always)]
 unsafe fn retain_fast(plan:&Plan,data:*const u8){
  if let Some(ops)=&plan.retain_ops{
   for op in ops{
    match *op{
     RetainOp::Ptr(off)=>retain_ptr(data.add(off)),
     RetainOp::TaggedPtr{tag_offset,expected_tag,ptr_offset}=>{
      if *data.add(tag_offset)==expected_tag{
       retain_ptr(data.add(ptr_offset));
      }
     }
    }
   }
  }else{
   retain_children(&plan.shape,data);
  }
 }

 pub struct Plan{
  operation:u8,
  size:usize,
  tag:u8,
  offset:usize,
  out_size:usize,
  digest:[u8;16],
  shape:Arc<ValueShape>,
  has_heap_ptr:bool,
  retain_ops:Option<Vec<RetainOp>>,
 }
 impl Plan{pub fn operation_code(&self)->u8{self.operation}}

 fn shape_registry()->&'static Mutex<HashMap<[u8;16],Arc<ValueShape>>>{
  static REG:OnceLock<Mutex<HashMap<[u8;16],Arc<ValueShape>>>>=OnceLock::new();
  REG.get_or_init(||Mutex::new(HashMap::new()))
 }

 fn contains_heap_ptr(shape:&ValueShape)->bool{
  match shape{
   ValueShape::HeapText|ValueShape::Atom|ValueShape::Binary|ValueShape::Vector(_)|ValueShape::Map(_)=>true,
   ValueShape::I64|ValueShape::U64|ValueShape::Narrow(_)|ValueShape::Float(_)|ValueShape::Wide(_)|ValueShape::Char|ValueShape::Bool|ValueShape::Text|ValueShape::Slice(_)=>false,
   ValueShape::Array(inner,_)|ValueShape::Option(inner)=>contains_heap_ptr(inner),
   ValueShape::Result(ok,err)=>contains_heap_ptr(ok)||contains_heap_ptr(err),
   ValueShape::Struct{fields,..}=>fields.iter().any(|(_,s)|contains_heap_ptr(s)),
   ValueShape::Enum{variants,..}=>variants.iter().any(|(_,p)|p.as_ref().is_some_and(contains_heap_ptr)),
  }
 }

 unsafe fn retain_children(shape:&ValueShape,data:*const u8){
  match shape{
   ValueShape::HeapText|ValueShape::Atom|ValueShape::Binary|ValueShape::Vector(_)|ValueShape::Map(_)=>{
    let p=ptr::read_unaligned(data.cast::<*mut u8>());
    if !p.is_null()&&!is_vm_cell_handle_ptr(p){
     let rc=ptr::read_unaligned(p.cast::<u64>());
     if rc>0&&rc<u64::MAX{
      ptr::write_unaligned(p.cast::<u64>(),rc+1);
     }
    }
   }
   ValueShape::Array(inner,count)=>{
    if let Ok(layout)=inner.layout(){
     for i in 0..*count{retain_children(inner,data.add(i*layout.size));}
    }
   }
   ValueShape::Struct{fields,..}=>{
    for (idx,(_,child)) in fields.iter().enumerate(){
     if let Ok((offset,_))=shape.field_slot(idx){
      retain_children(child,data.add(offset));
     }
    }
   }
   ValueShape::Option(inner)=>{
    if *data==1{
     if let Ok(slot)=shape.variant_slot(SumVariant::Some){
      if let Some(off)=slot.payload_offset{retain_children(inner,data.add(off));}
     }
    }
   }
   ValueShape::Result(ok,err)=>{
    let tag=*data;
    let (variant,inner)=if tag==0{(SumVariant::Ok,ok)}else if tag==1{(SumVariant::Err,err)}else{return;};
    if let Ok(slot)=shape.variant_slot(variant){
     if let Some(off)=slot.payload_offset{retain_children(inner,data.add(off));}
    }
   }
   ValueShape::Enum{variants,..}=>{
    let tag=*data as usize;
    if let Some((_,Some(inner)))=variants.get(tag){
     if let Ok(slot)=shape.variant_slot(SumVariant::Named(tag as u8)){
      if let Some(off)=slot.payload_offset{retain_children(inner,data.add(off));}
     }
    }
   }
   _=>{}
  }
 }

 thread_local!{
  static RESOLVED:RefCell<HashMap<usize,(usize,Arc<Plan>)>>=RefCell::new(HashMap::new());
 }

 pub fn enabled()->bool{
  static ON:OnceLock<bool>=OnceLock::new();
  let env_enabled=*ON.get_or_init(||{
   match std::env::var("UCELL_HEAP_FAST"){
    Ok(v)=>!matches!(v.trim().to_ascii_lowercase().as_str(),"0"|"off"|"false"|"no"),
    Err(_)=>true,
   }
  });
  env_enabled&&!meter::is_active()
 }

 pub unsafe fn owns(_pointer:*mut c_void)->bool{false}

 /// Lazily materialize a `UCELFAST` inline snapshot into canonical portable
 /// wire bytes when it crosses any `decode(ValueShape::Binary)` boundary.
 pub unsafe fn try_materialize(bytes:&[u8],budget:&mut Budget)->Result<Option<Vec<u8>>>{
  if bytes.len()<PREFIX_LEN||&bytes[..MAGIC.len()]!=MAGIC{return Ok(None);}
  let mut digest=[0u8;16];
  digest.copy_from_slice(&bytes[MAGIC.len()..PREFIX_LEN]);
  let shape={
   let reg=shape_registry().lock().map_err(|_|())?;
   reg.get(&digest).cloned().ok_or(())?
  };
  let expected_size=shape.layout().map_err(|_|())?.size;
  if bytes.len()!=PREFIX_LEN+expected_size{return Err(());}
  let value=decode(shape.as_ref(),bytes.as_ptr().add(PREFIX_LEN),budget)?;
  let encoded=value_wire::encode_digested(shape.as_ref(),&digest,&value).map_err(|_|())?;
  Ok(Some(encoded))
 }

 /// Resolve by the static literal's address.
 pub unsafe fn resolved_raw(pointer:*const u8,length:usize)->Option<Arc<Plan>>{
  let key=pointer as usize;
  RESOLVED.with(|cache|{
   let mut cache=cache.borrow_mut();
   if let Some((seen,hit))=cache.get(&key){
    if *seen==length{return Some(Arc::clone(hit));}
   }
   if pointer.is_null()||length>heap_codec::MAX_SCHEMA*2+64{return None;}
   let name=std::str::from_utf8(slice::from_raw_parts(pointer,length)).ok()?;
   if !heap_codec::is_builtin(name){return None;}
   let prepared=heap_codec::Prepared::new(name).ok()?;
   let operation=prepared.operation_code();
   if operation>1{return None;}
   if ucellc_mir::owned_boundary::contains_carrier(prepared.shape()){return None;}
   let size=prepared.shape().layout().ok()?.size;
   let result=prepared.result_shape()?;
   let slot=result.variant_slot(SumVariant::Ok).ok()?;
   let digest=*prepared.digest();
   let shape=Arc::new(prepared.shape().clone());
   if let Ok(mut reg)=shape_registry().lock(){
    reg.entry(digest).or_insert_with(||Arc::clone(&shape));
   }
   let has_heap_ptr=contains_heap_ptr(shape.as_ref());
   let retain_ops=if has_heap_ptr{
    let mut ops=Vec::new();
    if collect_retain_ops(shape.as_ref(),0,None,&mut ops){Some(ops)}else{None}
   }else{None};
   let plan=Arc::new(Plan{
    operation,size,tag:slot.tag,
    offset:slot.payload_offset?,
    out_size:result.layout().ok()?.size,
    digest,shape,has_heap_ptr,retain_ops,
   });
   cache.insert(key,(length,Arc::clone(&plan)));
   Some(plan)
  })
 }

 unsafe fn ok_slot(plan:&Plan,output:*mut u8){
  ptr::write_bytes(output,0,plan.out_size);
  *output=plan.tag;
 }

 const ARENA_CHUNK:usize=1<<20;
 struct Arena{base:*mut u8,used:usize,cap:usize}
 thread_local!{
  static ARENA:RefCell<Arena>=const{RefCell::new(Arena{base:ptr::null_mut(),used:0,cap:0})};
 }
 unsafe fn arena_alloc(size:usize)->*mut u8{
  ARENA.with(|slot|{
   let mut arena=slot.borrow_mut();
   let aligned=(size+7)&!7;
   if arena.used.saturating_add(aligned)>arena.cap{
    let cap=ARENA_CHUNK.max(aligned);
    let base=system_malloc(cap).cast::<u8>();
    if base.is_null(){return ptr::null_mut();}
    arena.base=base;arena.cap=cap;arena.used=0;
   }
   let result=arena.base.add(arena.used);
   arena.used+=aligned;
   result
  })
 }

 /// Blob layout: [24B heap header][8B magic][16B shape digest][size B inline snapshot].
 pub unsafe fn pack(plan:&Plan,input:*const u8,output:*mut u8)->Result<()>{
  if plan.size==0||plan.size>MAX_WORK{return Err(());}
  let payload=PREFIX_LEN+plan.size;
  let (blob,initial_rc)=if plan.has_heap_ptr{
   (arena_alloc(HEADER+payload),1u64<<40)
  }else{
   (system_malloc(HEADER+payload).cast::<u8>(),1u64)
  };
  if blob.is_null(){return Err(());}
  ptr::write_unaligned(blob.cast::<u64>(),initial_rc);
  ptr::write_unaligned(blob.add(8).cast::<u64>(),payload as u64);
  ptr::write_unaligned(blob.add(16).cast::<u64>(),payload as u64);
  ptr::copy_nonoverlapping(MAGIC.as_ptr(),blob.add(HEADER),MAGIC.len());
  ptr::copy_nonoverlapping(plan.digest.as_ptr(),blob.add(HEADER+MAGIC.len()),DIGEST_LEN);
  ptr::copy_nonoverlapping(input,blob.add(HEADER+PREFIX_LEN),plan.size);
  if plan.has_heap_ptr{
   retain_fast(plan,input);
  }
  ok_slot(plan,output);
  ptr::write_unaligned(output.add(plan.offset).cast::<*mut u8>(),blob);
  Ok(())
 }

 pub unsafe fn unpack(plan:&Plan,input:*const u8,output:*mut u8)->Result<()>{
  let blob=ptr::read_unaligned(input.cast::<*mut u8>());
  if blob.is_null()||is_vm_cell_handle_ptr(blob){return Err(());}
  let len=ptr::read_unaligned(blob.add(8).cast::<u64>()) as usize;
  if len!=PREFIX_LEN+plan.size{return Err(());}
  if slice::from_raw_parts(blob.add(HEADER),MAGIC.len())!=MAGIC{return Err(());}
  if slice::from_raw_parts(blob.add(HEADER+MAGIC.len()),DIGEST_LEN)!=plan.digest{return Err(());}
  ok_slot(plan,output);
  let dst=output.add(plan.offset);
  ptr::copy_nonoverlapping(blob.add(HEADER+PREFIX_LEN),dst,plan.size);
  if plan.has_heap_ptr{
   retain_fast(plan,dst);
  }
  Ok(())
 }
}

/// Compiler-owned typed Heap node codec. Schema is part of the exact intrinsic
/// name; all work uses the same allocation/fuel meter as other native values.
/// # Safety
/// `name` is readable for `length` bytes; input/output obey the named schema's
/// private native ABI and refer to distinct live compiler-created allocations.
#[no_mangle]
pub unsafe extern "C" fn ucell_heap_codec_v1(name:*const u8,length:usize,count:u32,inputs:*const *const u8,output:*mut u8)->u32{
 // The hot loop must not pay for a panic boundary plus a 373-byte UTF-8
 // validation on every chain node. Resolve once by literal address and keep
 // the pack/unpack entirely outside catch_unwind; the general path below
 // still has the original validation and panic containment.
 if heap_fast::enabled()&&count==1&&!inputs.is_null(){
  unsafe{
   if let Some(plan)=heap_fast::resolved_raw(name,length){
    let input=*inputs;
    let fast=match plan.operation_code(){
     0=>heap_fast::pack(&plan,input,output),
     1=>heap_fast::unpack(&plan,input,output),
     _=>Err(()),
    };
    if fast.is_ok(){return 0;}
   }
  }
 }
 match std::panic::catch_unwind(||{
  if name.is_null()||length>ucellc_mir::heap_codec::MAX_SCHEMA*2+64{return Err(());}
  let name=std::str::from_utf8(slice::from_raw_parts(name,length)).map_err(|_|())?;
  if !ucellc_mir::heap_codec::is_builtin(name)||ucellc_mir::heap_codec::is_owned(name){return Err(());}
  execute_named(name,count,inputs,output)
 }){Ok(Ok(()))=>0,_=>1}
}

#[cfg(test)]
mod tests {
 use super::*;
 fn operation(name:&str)->u32{ucellc_parser::value_builtins::NAMES.iter().position(|n|*n==name).unwrap() as u32}
 #[test]
 fn typed_heap_native_abi_preserves_input_and_returns_owned_bytes(){unsafe{
  let value=u64::MAX;let input=(&value as *const u64).cast::<u8>();let mut packed=[0u64;2];let pack=ucellc_mir::heap_codec::name(&ValueShape::U64,false).unwrap();
  assert_eq!(ucell_heap_codec_v1(pack.as_ptr(),pack.len(),1,&input,packed.as_mut_ptr().cast()),0);assert_eq!(packed[0],0);assert_eq!(value,u64::MAX);
  let address=(&packed[1] as *const u64).cast::<u8>();let mut output=[0u64;2];let unpack=ucellc_mir::heap_codec::name(&ValueShape::U64,true).unwrap();
  assert_eq!(ucell_heap_codec_v1(unpack.as_ptr(),unpack.len(),1,&address,output.as_mut_ptr().cast()),0);assert_eq!(output,[0,u64::MAX]);
  assert_eq!(ucell_heap_codec_v1(unpack.as_ptr(),unpack.len(),0,ptr::null(),ptr::null_mut()),1);
  free((packed[1] as *mut u8).cast());
 }}
 #[test]
 fn native_codec_abi_rejects_invalid_envelopes_before_reading_arguments(){unsafe{
  let mut output=0u64;
  assert_eq!(ucell_value_codec_v1(u32::MAX,0,ptr::null(),ptr::null_mut()),1);
  assert_eq!(ucell_value_codec_v1(operation("std::json::is_null"),0,ptr::null(),(&mut output as *mut u64).cast()),1);
  assert_eq!(ucell_value_codec_v1(operation("std::json::null"),0,ptr::null(),ptr::null_mut()),1);
 }}
 #[test]
 fn native_codec_result_owns_a_separate_c_buffer_and_preserves_borrowed_input(){unsafe{
  let mut input_allocations=Allocations::default();
  let input=input_allocations.bytes(br#"{"a":1,"\u0061":2}"#).unwrap();
  let address=(&input as *const *mut u8).cast::<u8>();
  let mut output=[0u64;2];
  assert_eq!(ucell_value_codec_v1(operation("std::json::parse"),1,&address,output.as_mut_ptr().cast()),0);
  assert_eq!(output[0],1); // Result::Err, payload aligned at byte 8.
  let error=output[1] as *mut u8;
  assert_ne!(error,input);
  assert_eq!(ptr::read_unaligned(input.cast::<u64>()),1);
  let length=ptr::read_unaligned(error.add(8).cast::<u64>()) as usize;
  assert!(std::str::from_utf8(slice::from_raw_parts(error.add(24),length)).unwrap().contains("duplicate"));
  free(error.cast()); // same allocator as generated LLVM release.
 }}
 #[test]
 fn c7_ffi_rejects_vm_cell_handle_pointers_without_dereferencing(){unsafe{
  // Mint a real VM cell handle (bit 63 set) and offer its raw bits as a native
  // pointer to `ucell_heap_codec_v1`. Must fail closed without dereferencing.
  let own_pack = heap_codec::Prepared::new(&heap_codec::owned_name(&ValueShape::U64, false).unwrap()).unwrap();
  let Value::Ok(boxed) = own_pack.execute(&[&Value::U64(123)]).unwrap() else { panic!() };
  let Value::Owned(handle) = *boxed else { panic!() };
  let fake_ptr_word = handle.raw();
  assert_ne!(fake_ptr_word & (1u64 << 63), 0);
  let input = (&fake_ptr_word as *const u64).cast::<u8>();
  let mut output = [0u64; 2];
  let heap_unpack = heap_codec::name(&ValueShape::U64, true).unwrap();
  assert_eq!(ucell_heap_codec_v1(heap_unpack.as_ptr(), heap_unpack.len(), 1, &input, output.as_mut_ptr().cast()), 1);
 }}
 #[test]
 fn c7_ffi_heap_codec_rejects_owned_intrinsics(){unsafe{
  let value = 42u64;
  let input = (&value as *const u64).cast::<u8>();
  let mut output = [0u64; 2];
  let own_pack = heap_codec::owned_name(&ValueShape::U64, false).unwrap();
  let own_unpack = heap_codec::owned_name(&ValueShape::U64, true).unwrap();
  assert_eq!(ucell_heap_codec_v1(own_pack.as_ptr(), own_pack.len(), 1, &input, output.as_mut_ptr().cast()), 1);
  assert_eq!(ucell_heap_codec_v1(own_unpack.as_ptr(), own_unpack.len(), 1, &input, output.as_mut_ptr().cast()), 1);
 }}
 #[test]
 fn c7_native_bridge_materializes_lazy_heap_and_rejects_owned_handle(){
  let heap_pack = heap_codec::Prepared::new(&heap_codec::name(&ValueShape::U64, false).unwrap()).unwrap();
  let Value::Ok(lazy) = heap_pack.execute_lazy(&[&Value::U64(999)]).unwrap() else { panic!() };
  let Value::Ok(eager) = heap_pack.execute(&[&Value::U64(999)]).unwrap() else { panic!() };
  let mut buf = native::Buffer::encode(ValueShape::Binary, &lazy).expect("lazy heap must materialize across native bridge");
  assert_eq!(unsafe { buf.accept().unwrap() }, *eager);

  let own_pack = heap_codec::Prepared::new(&heap_codec::owned_name(&ValueShape::U64, false).unwrap()).unwrap();
  let Value::Ok(owned) = own_pack.execute(&[&Value::U64(999)]).unwrap() else { panic!() };
  assert!(native::Buffer::encode(ValueShape::U64, &owned).is_err(), "VM OwnedHandle must never cross C ABI as raw u64");
 }
 #[test]
 fn aot_lazy_heap_materializes_bit_identical_to_eager_wire_and_checks_digest(){unsafe{
  let pack_name = heap_codec::name(&ValueShape::U64, false).unwrap();
  let unpack_name = heap_codec::name(&ValueShape::U64, true).unwrap();
  let wrong_unpack = heap_codec::name(&ValueShape::I64, true).unwrap();
  let input_val: u64 = 0x1234_5678_9abc_def0;
  let input_ptr = (&input_val as *const u64).cast::<u8>();
  let mut packed = [0u64; 2];
  assert_eq!(ucell_heap_codec_v1(pack_name.as_ptr(), pack_name.len(), 1, &input_ptr, packed.as_mut_ptr().cast()), 0);
  assert_eq!(packed[0], 0);
  // Decode through the Binary boundary must materialize bit-identical portable wire bytes.
  let blob_ptr = (&packed[1] as *const u64).cast::<u8>();
  let mut budget = Budget { bytes: MAX_WORK, nodes: 1024 };
  let decoded = decode(&ValueShape::Binary, blob_ptr, &mut budget).unwrap();
  let eager = heap_codec::Prepared::new(&pack_name).unwrap().execute(&[&Value::U64(input_val)]).unwrap();
  let Value::Ok(expected) = eager else { panic!() };
  assert_eq!(decoded, *expected, "lazy AOT Heap must materialize bit-identical to eager wire");
  // Unpack with matching shape succeeds.
  let mut out = [0u64; 2];
  assert_eq!(ucell_heap_codec_v1(unpack_name.as_ptr(), unpack_name.len(), 1, &blob_ptr, out.as_mut_ptr().cast()), 0);
  assert_eq!(out, [0, input_val]);
  // Unpack with wrong shape digest fails cleanly (Err variant tag 1, not silent transmute).
  let mut wrong_out = [0u64; 2];
  let rc = ucell_heap_codec_v1(wrong_unpack.as_ptr(), wrong_unpack.len(), 1, &blob_ptr, wrong_out.as_mut_ptr().cast());
  assert!(rc != 0 || wrong_out[0] == 1, "wrong shape unpack must fail closed");
  free((packed[1] as *mut u8).cast());
 }}
}

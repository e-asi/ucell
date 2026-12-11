//! Private, same-image native value ABI. This executes bounded codec primitives,
//! never MIR. Borrowed arguments use the LLVM layout planner; returned allocations
//! use the same C allocator and 24-byte header as the LLVM ownership helpers.
use std::{ffi::c_void, ptr, slice};
use celc_mir::{codecs, heap_codec, sum_layout::{Value, ValueShape, SumVariant, MAX_ATOM_BYTES}};

extern "C" { #[link_name="malloc"] fn system_malloc(size: usize) -> *mut c_void; #[link_name="free"] fn system_free(pointer: *mut c_void); }
unsafe fn malloc(size:usize)->*mut c_void{meter::allocate(size)}
unsafe fn free(pointer:*mut c_void){
 meter::release(pointer)
}
pub mod native;
mod meter;
#[cfg(feature="native-memory-audit")]
pub mod audit;
type Result<T> = std::result::Result<T, ()>;
#[inline]
fn max_work() -> usize { celc_mir::sum_layout::max_heap_bytes() }
#[inline]
fn max_nodes() -> usize { celc_mir::sum_layout::max_container_items() }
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
#[inline]
pub(crate) unsafe fn load_refs(pointer: *const u8) -> Result<u64> {
    if !(pointer as usize).is_multiple_of(std::mem::align_of::<u64>()) {
        return Err(());
    }
    Ok(std::sync::atomic::AtomicU64::from_ptr(pointer.cast_mut().cast::<u64>())
        .load(std::sync::atomic::Ordering::Acquire))
}
unsafe fn header(source: *const u8, stride: usize, budget: &mut Budget) -> Result<(*const u8, usize)> {
    let pointer = ptr::read_unaligned(source.cast::<*const u8>());
    if pointer.is_null() || is_vm_cell_handle_ptr(pointer) { return Err(()); }
    let refs = load_refs(pointer)?;
    let len = usize::try_from(ptr::read_unaligned(pointer.add(8).cast::<u64>())).map_err(|_| ())?;
    let cap = usize::try_from(ptr::read_unaligned(pointer.add(16).cast::<u64>())).map_err(|_| ())?;
    if refs == 0 || len > cap || cap.checked_mul(stride).ok_or(())? > max_work() { return Err(()); }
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
        let limit = max_work();
        let bytes = cap.checked_mul(stride).filter(|&bytes| bytes <= limit).ok_or(())?;
        if len > used || used > cap || cap > max_nodes() {
            return Err(());
        }
        let data = pointer.add(24);
        let flags = if mark != 0 {
            if cap == 0 || cap > (1 << 29) { return Err(()); }
            let bucket_bytes = cap.checked_next_power_of_two().and_then(|p| p.checked_mul(8)).ok_or(())?;
            let ranks_bytes = cap.checked_mul(4).ok_or(())?;
            let sidecar = bucket_bytes.checked_add(ranks_bytes).and_then(|s| s.checked_add(cap)).ok_or(())?;
            if bytes.checked_add(sidecar).is_none_or(|total| total > limit) { return Err(()); }
            let flags_offset = bytes.checked_add(bucket_bytes).and_then(|o| o.checked_add(ranks_bytes)).ok_or(())?;
            Some(data.add(flags_offset))
        } else {
            None
        };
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
            if len > max_work() || *shape == ValueShape::Atom && len > MAX_ATOM_BYTES { return Err(()); }
            if matches!(shape, ValueShape::Binary) {
                let blob = ptr::read_unaligned(source.cast::<*const u8>());
                if load_refs(blob)? & heap_fast::SNAPSHOT != 0 {
                    Value::Bytes(heap_fast::materialize(blob, budget)?.into())
                } else {
                    let bytes = slice::from_raw_parts(data, len);
                    Value::Bytes(bytes.to_vec().into())
                }
            }
            else {
                let bytes = slice::from_raw_parts(data, len);
                let text = std::str::from_utf8(bytes).map_err(|_| ())?;
                if *shape == ValueShape::Atom { Value::atom(text).map_err(|_| ())? }
                else { Value::Text(text.to_owned()) }
            }
        }
        ValueShape::Struct { fields, .. } => {
            let mut values = Vec::new();
            values.try_reserve_exact(fields.len()).map_err(|_| ())?;
            for slot in shape.field_slots().map_err(|_|())? {
                let (offset,child,_)=slot.map_err(|_|())?;
                values.push(decode(child, source.add(offset), budget)?);
            }
            Value::Record(values)
        }
        ValueShape::Map(child) => {
            let pointer = ptr::read_unaligned(source.cast::<*const u8>());
            if pointer.is_null() || is_vm_cell_handle_ptr(pointer) || load_refs(pointer)? == 0 { return Err(()); }
            let stride = child.layout().map_err(|_| ())?.size;
            let storage = MapStorage::read(pointer, stride)?;
            budget.take(storage.used.checked_mul(stride).ok_or(())?)?;
            let mut entries = Vec::new();
            entries.try_reserve_exact(storage.len).map_err(|_| ())?;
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
            let mut values = Vec::new();
            values.try_reserve_exact(len).map_err(|_| ())?;
            for index in 0..len { values.push(decode(child, data.add(index * stride), budget)?); }
            let p=ptr::read_unaligned(source.cast::<*const u8>());
            let capacity=ptr::read_unaligned(p.add(16).cast::<u64>()) as usize;
            Value::Vector { elements: values.into(), capacity }
        }
        ValueShape::Option(_)|ValueShape::Result(_,_)|ValueShape::Enum{..}=>{
            let tag=if shape.tag_size()==4{ptr::read_unaligned(source.cast::<u32>())}else{u32::from(*source)};
            let variant=match shape{ValueShape::Option(_)=>if tag==0{SumVariant::None}else if tag==1{SumVariant::Some}else{return Err(());},ValueShape::Result(_,_)=>if tag==0{SumVariant::Ok}else if tag==1{SumVariant::Err}else{return Err(());},_=>SumVariant::Named(tag)};
            let slot=shape.variant_slot(variant).map_err(|_|())?;
            let payload=slot.payload.map(|child|decode(child,source.add(slot.payload_offset.ok_or(())?),budget).map(Box::new)).transpose()?;
            match variant{SumVariant::None=>Value::None,SumVariant::Some=>Value::Some(payload.ok_or(())?),SumVariant::Ok=>Value::Ok(payload.ok_or(())?),SumVariant::Err=>Value::Err(payload.ok_or(())?),SumVariant::Named(tag)=>Value::Variant{tag,payload}}
        }
        ValueShape::Slice(child) => {
            let stride = child.layout().map_err(|_| ())?.size;
            let (data, len) = header(source, stride, budget)?;
            let mut values = Vec::new();
            values.try_reserve_exact(len).map_err(|_| ())?;
            for index in 0..len { values.push(decode(child, data.add(index * stride), budget)?); }
            Value::Slice(values)
        }
        ValueShape::Array(child, length) => {
            let stride = child.layout().map_err(|_| ())?.size;
            let mut values = Vec::new();
            values.try_reserve_exact(*length).map_err(|_| ())?;
            for i in 0..*length { values.push(decode(child, source.add(i * stride), budget)?); }
            Value::Array(values)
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
        let size=storage.checked_mul(stride).filter(|size|*size<=max_work()).ok_or(())?;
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
            let limit=max_nodes().min(max_work()/stride.max(1));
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
        (ValueShape::Slice(child),Value::Slice(values))=>{
            let stride=child.layout().map_err(|_|())?.size;
            let pointer=allocations.buffer(values.len(),values.len(),stride)?;
            for(i,value)in values.iter().enumerate(){encode(child,value,pointer.add(24+i*stride),allocations)?;}
            ptr::write_unaligned(target.cast(),pointer);
        }
        (ValueShape::Array(child,_),Value::Array(values))=>{
            let stride=child.layout().map_err(|_|())?.size;
            for(i,value)in values.iter().enumerate(){encode(child,value,target.add(i*stride),allocations)?;}
        }
        (ValueShape::Text,Value::Text(text))if text.len()<=240=>{ptr::write_unaligned(target.cast::<u64>(),text.len() as u64);ptr::copy_nonoverlapping(text.as_ptr(),target.add(8),text.len());}
        (ValueShape::Enum{..},Value::Variant{tag,payload})=>{
            let slot=shape.variant_slot(SumVariant::Named(*tag)).map_err(|_|())?;
            if shape.tag_size()==4{ptr::write_unaligned(target.cast::<u32>(),*tag);}else{*target=*tag as u8;}
            if let Some(value)=payload{encode(slot.payload.ok_or(())?,value,target.add(slot.payload_offset.ok_or(())?),allocations)?;}
        }
        (ValueShape::Struct { fields, .. }, Value::Record(values)) if fields.len() == values.len() => {
            for (slot,value) in shape.field_slots().map_err(|_|())?.zip(values) {
                let (offset,child,_)=slot.map_err(|_|())?;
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
            *target = slot.tag as u8;
            encode(slot.payload.ok_or(())?, payload, target.add(slot.payload_offset.ok_or(())?), allocations)?;
        }
        _ => return Err(()),
    }
    Ok(())
}
unsafe fn execute(operation: u32, count: u32, inputs: *const *const u8, output: *mut u8) -> Result<()> {
    let name = *celc_parser::value_builtins::NAMES.get(operation as usize).ok_or(())?;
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
        ordinary = celc_mir::nested::value_intrinsic_signature(name).ok_or(())?;
        &ordinary
    };
    if count as usize != signature.parameters.len() || output.is_null() || (count > 0 && inputs.is_null()) { return Err(()); }
    let mut values = Vec::with_capacity(count as usize);
    let mut budget = Budget { bytes: max_work(), nodes: max_nodes() };
    for (index, shape) in signature.parameters.iter().enumerate() {
        let source = *inputs.add(index);
        if source.is_null() { return Err(()); }
        values.push(decode(shape, source, &mut budget)?);
    }
    let borrowed = values.iter().collect::<Vec<_>>();
    let work=values.iter().map(native::logical_bytes).sum::<usize>();
    if !meter::charge(1+(work as u64)/64){return Err(());}
    let expanded=if name=="std::term::decode_tokens"{codecs::expanded_token_scratch(work)}else{0};
    let _scratch=meter::scratch(work.checked_mul(40).and_then(|n|n.checked_add(1024+expanded)).ok_or(())?)?;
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
pub unsafe extern "C" fn cel_value_codec_v1(operation: u32, count: u32, inputs: *const *const u8, output: *mut u8) -> u32 {
    match std::panic::catch_unwind(|| execute(operation, count, inputs, output)) {
        Ok(Ok(())) => 0, _ => 1,
    }
}
mod heap_fast;

/// Compiler-owned typed Heap node codec. Schema is part of the exact intrinsic
/// name; all work uses the same allocation/fuel meter as other native values.
/// # Safety
/// `name` is readable for `length` bytes; input/output obey the named schema's
/// private native ABI and refer to distinct live compiler-created allocations.
#[no_mangle]
pub unsafe extern "C" fn cel_heap_codec_v1(name:*const u8,length:usize,count:u32,inputs:*const *const u8,output:*mut u8)->u32{
 // Also accept callers of the general ABI. Wire bytes and metered calls keep
 // the bounded portable codec, including its status and Result distinction.
 if heap_fast::enabled()&&count==1&&!inputs.is_null()&&!output.is_null(){
  unsafe{
   if let Some(plan)=heap_fast::resolve(name,length){
    let input=*inputs;
    if !input.is_null()&&heap_fast::execute(plan,input,output).is_ok(){return 0;}
   }
  }
 }
 match std::panic::catch_unwind(||{
  if name.is_null()||length>celc_mir::heap_codec::MAX_SCHEMA*2+64{return Err(());}
  let name=std::str::from_utf8(slice::from_raw_parts(name,length)).map_err(|_|())?;
  if !celc_mir::heap_codec::is_builtin(name)||celc_mir::heap_codec::is_owned(name){return Err(());}
  execute_named(name,count,inputs,output)
 }){Ok(Ok(()))=>0,_=>1}
}

#[cfg(test)]
mod tests {
 use super::*;
 fn operation(name:&str)->u32{celc_parser::value_builtins::NAMES.iter().position(|n|*n==name).unwrap() as u32}
 #[test]
 fn typed_heap_native_abi_preserves_input_and_returns_owned_bytes(){unsafe{
  let value=u64::MAX;let input=(&value as *const u64).cast::<u8>();let mut packed=[0u64;2];let pack=celc_mir::heap_codec::name(&ValueShape::U64,false).unwrap();
  assert_eq!(cel_heap_codec_v1(pack.as_ptr(),pack.len(),1,&input,packed.as_mut_ptr().cast()),0);assert_eq!(packed[0],0);assert_eq!(value,u64::MAX);
  let address=(&packed[1] as *const u64).cast::<u8>();let mut output=[0u64;2];let unpack=celc_mir::heap_codec::name(&ValueShape::U64,true).unwrap();
  assert_eq!(cel_heap_codec_v1(unpack.as_ptr(),unpack.len(),1,&address,output.as_mut_ptr().cast()),0);assert_eq!(output,[0,u64::MAX]);
  assert_eq!(cel_heap_codec_v1(unpack.as_ptr(),unpack.len(),0,ptr::null(),ptr::null_mut()),1);
  native::release(&ValueShape::Binary,address);
 }}
 #[test]
 fn native_pack_preserves_signed_bits_and_byte_order(){unsafe{
  for (name,word,little,expected) in [
   ("std::binary::pack_i64",(-2_i64) as u64,0_u8,[255,255,255,255,255,255,255,254]),
   ("std::binary::pack_u64",0xffeeddccbbaa9988,1,[136,153,170,187,204,221,238,255]),
  ]{
   let inputs=[(&word as *const u64).cast::<u8>(),&little];
   let mut handle=0u64;
   assert_eq!(cel_value_codec_v1(operation(name),2,inputs.as_ptr(),(&mut handle as *mut u64).cast()),0);
   let pointer=(&handle as *const u64).cast();
   let value=decode(&ValueShape::Binary,pointer,&mut Budget{bytes:max_work(),nodes:max_nodes()}).unwrap();
   assert_eq!(value,Value::bytes(expected.to_vec()));
   native::release(&ValueShape::Binary,pointer);
  }
 }}
 #[test]
 fn native_unpack_u64_preserves_endianness_and_rejects_wrong_lengths(){unsafe{
  let bytes=[0xff,0xee,0xdd,0xcc,0xbb,0xaa,0x99,0x88];
  let op=operation("std::binary::unpack_u64");
  let decode=|length:u64,little:u8|{
   let storage=[1u64,length,8,u64::from_ne_bytes(bytes)];
   let address=storage.as_ptr();
   let inputs=[(&address as *const *const u64).cast(),&little];
   let mut output=0u64;
   let status=cel_value_codec_v1(op,2,inputs.as_ptr(),(&mut output as *mut u64).cast());
   (status,output)
  };
  assert_eq!(decode(8,0),(0,u64::from_be_bytes(bytes)));
  assert_eq!(decode(8,1),(0,u64::from_le_bytes(bytes)));
  assert_eq!(decode(7,0).0,1);
 }}
 #[test]
 fn native_codec_abi_rejects_invalid_envelopes_before_reading_arguments(){unsafe{
  let mut output=0u64;
  assert_eq!(cel_value_codec_v1(u32::MAX,0,ptr::null(),ptr::null_mut()),1);
  assert_eq!(cel_value_codec_v1(operation("std::json::is_null"),0,ptr::null(),(&mut output as *mut u64).cast()),1);
  assert_eq!(cel_value_codec_v1(operation("std::json::null"),0,ptr::null(),ptr::null_mut()),1);
 }}
 #[test]
 fn native_codec_result_owns_a_separate_c_buffer_and_preserves_borrowed_input(){unsafe{
  let mut input_allocations=Allocations::default();
  let input=input_allocations.bytes(br#"{"a":1,"\u0061":2}"#).unwrap();
  let address=(&input as *const *mut u8).cast::<u8>();
  let mut output=[0u64;2];
  assert_eq!(cel_value_codec_v1(operation("std::json::parse"),1,&address,output.as_mut_ptr().cast()),0);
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
  // pointer to `cel_heap_codec_v1`. Must fail closed without dereferencing.
  let own_pack = heap_codec::Prepared::new(&heap_codec::owned_name(&ValueShape::U64, false).unwrap()).unwrap();
  let Value::Ok(boxed) = own_pack.execute(&[&Value::U64(123)]).unwrap() else { panic!() };
  let Value::Owned(handle) = *boxed else { panic!() };
  let fake_ptr_word = handle.raw();
  assert_ne!(fake_ptr_word & (1u64 << 63), 0);
  let input = (&fake_ptr_word as *const u64).cast::<u8>();
  let mut output = [0u64; 2];
  let heap_unpack = heap_codec::name(&ValueShape::U64, true).unwrap();
  assert_eq!(cel_heap_codec_v1(heap_unpack.as_ptr(), heap_unpack.len(), 1, &input, output.as_mut_ptr().cast()), 1);
 }}
 #[test]
 fn c7_ffi_heap_codec_rejects_owned_intrinsics(){unsafe{
  let value = 42u64;
  let input = (&value as *const u64).cast::<u8>();
  let mut output = [0u64; 2];
  let own_pack = heap_codec::owned_name(&ValueShape::U64, false).unwrap();
  let own_unpack = heap_codec::owned_name(&ValueShape::U64, true).unwrap();
  assert_eq!(cel_heap_codec_v1(own_pack.as_ptr(), own_pack.len(), 1, &input, output.as_mut_ptr().cast()), 1);
  assert_eq!(cel_heap_codec_v1(own_unpack.as_ptr(), own_unpack.len(), 1, &input, output.as_mut_ptr().cast()), 1);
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
  assert_eq!(cel_heap_codec_v1(pack_name.as_ptr(), pack_name.len(), 1, &input_ptr, packed.as_mut_ptr().cast()), 0);
  assert_eq!(packed[0], 0);
  // Decode through the Binary boundary must materialize bit-identical portable wire bytes.
  let blob_ptr = (&packed[1] as *const u64).cast::<u8>();
  let mut budget = Budget { bytes: max_work(), nodes: 1024 };
  let decoded = decode(&ValueShape::Binary, blob_ptr, &mut budget).unwrap();
  let eager = heap_codec::Prepared::new(&pack_name).unwrap().execute(&[&Value::U64(input_val)]).unwrap();
  let Value::Ok(expected) = eager else { panic!() };
  assert_eq!(decoded, *expected, "lazy AOT Heap must materialize bit-identical to eager wire");
  // Unpack with matching shape succeeds.
  let mut out = [0u64; 2];
  assert_eq!(cel_heap_codec_v1(unpack_name.as_ptr(), unpack_name.len(), 1, &blob_ptr, out.as_mut_ptr().cast()), 0);
  assert_eq!(out, [0, input_val]);
  // Unpack with wrong shape digest fails cleanly (Err variant tag 1, not silent transmute).
  let mut wrong_out = [0u64; 2];
  let rc = cel_heap_codec_v1(wrong_unpack.as_ptr(), wrong_unpack.len(), 1, &blob_ptr, wrong_out.as_mut_ptr().cast());
  assert!(rc != 0 || wrong_out[0] == 1, "wrong shape unpack must fail closed");
  native::release(&ValueShape::Binary,blob_ptr);
 }}
}

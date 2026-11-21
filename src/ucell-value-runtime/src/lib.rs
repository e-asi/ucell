//! Private, same-image native value ABI. This executes bounded codec primitives,
//! never MIR. Borrowed arguments use the LLVM layout planner; returned allocations
//! use the same C allocator and 24-byte header as the LLVM ownership helpers.
use std::{ffi::c_void, ptr, slice};
use ucellc_mir::{codecs, sum_layout::{Value, ValueShape, SumVariant, MAX_ATOM_BYTES}};

extern "C" { #[link_name="malloc"] fn system_malloc(size: usize) -> *mut c_void; #[link_name="free"] fn system_free(pointer: *mut c_void); }
unsafe fn malloc(size:usize)->*mut c_void{meter::allocate(size)}
unsafe fn free(pointer:*mut c_void){meter::release(pointer)}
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
// All reads below require a live compiler-created allocation. Header validation
// bounds work; it does not turn arbitrary foreign pointers into a safe ABI.
unsafe fn header(source: *const u8, stride: usize, budget: &mut Budget) -> Result<(*const u8, usize)> {
    let pointer = ptr::read_unaligned(source.cast::<*const u8>());
    if pointer.is_null() { return Err(()); }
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
            if matches!(shape, ValueShape::Binary) { Value::Bytes(bytes.to_vec()) }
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
            if pointer.is_null() || ptr::read_unaligned(pointer.cast::<u64>()) == 0 { return Err(()); }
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
    if ucellc_mir::heap_codec::is_builtin(name)&&!meter::charge(1+(name.len() as u64)/64){return Err(());}
    let signature = ucellc_mir::nested::value_intrinsic_signature(name).ok_or(())?;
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
    let value = codecs::execute(name, &borrowed).map_err(|_| ())?;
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
/// Compiler-owned typed Heap node codec. Schema is part of the exact intrinsic
/// name; all work uses the same allocation/fuel meter as other native values.
/// # Safety
/// `name` is readable for `length` bytes; input/output obey the named schema's
/// private native ABI and refer to distinct live compiler-created allocations.
#[no_mangle]
pub unsafe extern "C" fn ucell_heap_codec_v1(name:*const u8,length:usize,count:u32,inputs:*const *const u8,output:*mut u8)->u32{
 match std::panic::catch_unwind(||{
  if name.is_null()||length>ucellc_mir::heap_codec::MAX_SCHEMA*2+64{return Err(());}
  let name=std::str::from_utf8(slice::from_raw_parts(name,length)).map_err(|_|())?;
  if !ucellc_mir::heap_codec::is_builtin(name){return Err(());}execute_named(name,count,inputs,output)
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
}

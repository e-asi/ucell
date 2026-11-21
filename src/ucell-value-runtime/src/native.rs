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
  let mut budget=Budget{bytes:MAX_WORK,nodes:65536};
  let value=super::decode(&self.shape,self.as_ptr(),&mut budget).map_err(|_|"native result decoding failed")?;
  self.shape.validate_value(&value).map_err(|e|e.0)?;Ok(value)
 }
 /// # Safety
 /// The failed native invocation has discarded all outputs and freed its own
 /// allocation ledger; these original input blocks have no escaping aliases.
 pub unsafe fn discard_failed(&mut self){self.owned=false;for p in self.original.drain(..){super::free(p);}}
}
unsafe fn release(shape:&ValueShape,source:*const u8){
 match shape{
  ValueShape::HeapText|ValueShape::Atom|ValueShape::Binary|ValueShape::Vector(_)|ValueShape::Map(_)=>{
   let pointer=ptr::read_unaligned(source.cast::<*mut u8>());if pointer.is_null(){return;}
   let refs=ptr::read_unaligned(pointer.cast::<u64>());if refs>1{ptr::write_unaligned(pointer.cast::<u64>(),refs-1);return;}
if refs==0{return;}
   if let ValueShape::Map(child)=shape{
    let stride=child.layout().unwrap().size;
    if let Ok(storage)=MapStorage::read(pointer,stride){
     for i in 0..storage.used{if storage.active(i){release(child,storage.data.add(i*stride));}}
    }
   }
   if let ValueShape::Vector(child)=shape{let stride=child.layout().unwrap().size;let len=ptr::read_unaligned(pointer.add(8).cast::<u64>()) as usize;let cap=ptr::read_unaligned(pointer.add(16).cast::<u64>()) as usize;if len<=cap&&cap.checked_mul(stride).is_some_and(|size|size<=MAX_WORK){for i in 0..len{release(child,pointer.add(24+i*stride));}}}
   super::free(pointer.cast());
  },
  ValueShape::Struct{fields,..}=>for(i,(_,child))in fields.iter().enumerate(){release(child,source.add(shape.field_slot(i).unwrap().0));},
  ValueShape::Option(_)|ValueShape::Result(_,_)|ValueShape::Enum{..}=>{
   let tag=*source;let variant=match shape{ValueShape::Option(_)=>if tag==0{SumVariant::None}else{SumVariant::Some},ValueShape::Result(_,_)=>if tag==0{SumVariant::Ok}else{SumVariant::Err},_=>SumVariant::Named(tag)};
   if let Ok(slot)=shape.variant_slot(variant){if let Some(child)=slot.payload{release(child,source.add(slot.payload_offset.unwrap()));}}
  },
  ValueShape::Array(child,_)|ValueShape::Slice(child)=>{
   let(offset,len)=if matches!(shape,ValueShape::Slice(_)){(8,ptr::read_unaligned(source.cast::<u64>()) as usize)}else{(0,if let ValueShape::Array(_,len)=shape{*len}else{0})};if len>shape.sequence_capacity().unwrap_or(0){return;}let stride=child.layout().unwrap().size;for i in 0..len{release(child,source.add(offset+i*stride));}
  },_=>{},
 }
}
impl Drop for Buffer{fn drop(&mut self){if self.owned{unsafe{release(&self.shape,self.as_ptr());}}}}

#[cfg(test)]mod tests{
 use super::*;
 #[test]
 fn native_owned_bridge_decodes_indexed_map_holes_in_insertion_order(){
  let shape=ValueShape::parse(&ucellc_parser::Type{
   name:"Map".into(),
   arguments:["i64","String"].map(|name|ucellc_parser::Type{name:name.into(),arguments:vec![]}).into(),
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
 #[test]fn native_owned_bridge_rejects_slice_length_outside_inline_layout(){
  let pair=ValueShape::Struct{name:"Pair".into(),fields:vec![("left".into(),ValueShape::U64),("right".into(),ValueShape::U64)]};
  let shape=ValueShape::Slice(Box::new(pair));let capacity=shape.sequence_capacity().unwrap();
  let mut buffer=Buffer::empty(shape).unwrap();buffer.words[0]=(capacity+1) as u64;
  assert!(unsafe{buffer.accept()}.is_err());
 }
 #[test]fn native_owned_bridge_nested_heap_values_and_tagged_layouts_roundtrip(){
  let json=ValueShape::parse(&ucellc_parser::Type{name:"Json".into(),arguments:vec![]}).unwrap();
  let shape=ValueShape::Option(Box::new(ValueShape::Vector(Box::new(json))));
  let value=Value::Some(Box::new(Value::Vector{elements:vec![Value::Record(vec![Value::Text("{\"message\":\"你好\"}".into())])],capacity:4}));
  let mut buffer=Buffer::encode(shape,&value).unwrap();assert_eq!(unsafe{buffer.accept().unwrap()},value);
 }
}

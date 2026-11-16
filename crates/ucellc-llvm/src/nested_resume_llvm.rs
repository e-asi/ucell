//! Compiler-generated *native* stackless continuation for recursive SSA.
//!
//! Each entrypoint performs a bounded number of original MIR instructions,
//! saves the next program counter and all live typed values into its own
//! frame, and returns Yielded without restarting any previous instruction.
//! This is distinct from nested_llvm's synchronous Actor fuel/fail ABI.
//!
//! The ABI is private to one signed CodeImage. Native code receives only
//! a frame pointer and a pointer to its remaining u32 instruction budget:
//!   0 Completed, 1 Yielded, 2 Failed, 3 InvalidFrame.
//! The frame is initialized and pinned by the Host. It is NEVER a durable
//! checkpoint format, C struct, stable cross-image ABI or guest-provided
//! untrusted pointer.
use std::collections::{BTreeMap,HashMap,HashSet};
use sha2::{Digest,Sha256};
use ucellc_mir::nested::{self,Exit,Function,Op,Reg};
use ucellc_mir::sum_layout::ValueShape;
use super::{CodegenError,Result,fail,symbol};
use super::nested_llvm::{self,Writer};

pub const FRAME_MAGIC:u64=u64::from_le_bytes(*b"UCELLS01");
pub const FRAME_HEADER_SIZE:usize=96;
pub const MAX_STACKLESS_FRAME_BYTES:usize=128*1024;
pub const MAX_STACKLESS_REGISTERS:usize=2048;
const MAX_NATIVE_STEPS:usize=65_536;
const MAX_NATIVE_LINES:usize=350_000;
const PC_FINISHED:u32=u32::MAX;
const PC_FAILED:u32=u32::MAX-1;
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Slot{
 pub offset:usize,pub kind:ValueShape,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct FrameLayout{
 pub registers:Vec<Slot>,
 pub output_reply:Option<Slot>,
 pub output_state:Vec<Slot>,
 pub size:usize,
 /// SHA-256 over this compiler's private function shape+CFG.
 /// This is identity, *not* cryptographic authorization.
 pub fingerprint:[u8;32],
}
#[derive(Clone,Debug)]
pub struct NativeStateMachine{
 pub entry_symbol:String,
 pub llvm_ir:String,
 pub layout:FrameLayout,
 pub entry_pc:u32,
 pub step_count:usize,
}
fn offset_slot(position:&mut usize,kind:&ValueShape)->Result<Slot>{
 fn named(shape:&ValueShape)->bool{
  match shape{
   ValueShape::Struct{..}|ValueShape::Enum{..}=>true,
   ValueShape::Text|ValueShape::HeapText|ValueShape::Vector(_)|ValueShape::Array(_,_)|ValueShape::Slice(_)|ValueShape::Map(_)|ValueShape::Binary=>true,
   ValueShape::Option(value)=>named(value),
   ValueShape::Result(ok,error)=>named(ok)||named(error),
   _=>false,
  }
 }
 if named(kind){return fail("native Actor continuation does not support struct/enum frames or array/slice/text frames");}
 let size=nested_llvm::size(kind)?;
 let offset=*position;
 *position=position.checked_add(size)
  .ok_or_else(||CodegenError("stackless frame layout overflow".into()))?;
 if *position>MAX_STACKLESS_FRAME_BYTES{
  return fail("stackless native frame exceeds 128 KiB");
 }
 Ok(Slot{offset,kind:kind.clone()})
}
impl FrameLayout{
 pub fn for_function(f:&Function)->Result<Self>{
  if !f.recoverable{
   return fail("native resumable profile requires a recoverable Actor function");
  }
  if f.kinds.len()>MAX_STACKLESS_REGISTERS{
   return fail("native resumable frame exceeds 2,048 SSA registers");
  }
  let mut bytes=FRAME_HEADER_SIZE;
  let mut registers=Vec::new();
  for kind in &f.kinds{registers.push(offset_slot(&mut bytes,kind)?);}
  let output_reply=f.signature.result.as_ref()
   .map(|shape|offset_slot(&mut bytes,shape)).transpose()?;
  let output_state=f.captures.iter()
   .map(|shape|offset_slot(&mut bytes,shape))
   .collect::<Result<Vec<_>>>()?;
  let mut hash=Sha256::new();
  hash.update(b"ucell.native.stackless.frame.v1\0");
  hash.update(format!("{:?}",f).as_bytes());
  hash.update((bytes as u64).to_le_bytes());
  let fingerprint:[u8;32]=hash.finalize().into();
  Ok(Self{registers,output_reply,output_state,
   size:bytes,fingerprint})
 }
}
#[derive(Clone,Copy)]
enum Step{Enter(usize),Op(usize,usize),Exit(usize)}
struct Plan{
 steps:Vec<Step>,entries:Vec<u32>,next:Vec<u32>,
}
fn plan(f:&Function)->Result<Plan>{
 let mut steps=Vec::new();
 let mut entries=Vec::new();
 let mut next=Vec::new();
 for (block_index,block) in f.blocks.iter().enumerate(){
  entries.push(u32::try_from(steps.len()+1).map_err(|_|
   CodegenError("native stackless PC overflow".into())
  )?);
  steps.push(Step::Enter(block_index));next.push(0);
  for (index,op) in block.operations.iter().enumerate(){
   if matches!(op,Op::Phi{..}){continue;}
   steps.push(Step::Op(block_index,index));next.push(0);
  }
  steps.push(Step::Exit(block_index));next.push(0);
  if steps.len()>MAX_NATIVE_STEPS{
   return fail("native stackless instruction step limit exceeded");
  }
 }
 for (i,slot) in next.iter_mut().enumerate(){
  *slot=u32::try_from(i+2).map_err(|_|
   CodegenError("native stackless PC overflow".into())
  )?;
 }
 Ok(Plan{steps,entries,next})
}
fn reg(r:Reg)->String{format!("%r{}",r.0)}
fn operands(op:&Op)->Vec<Reg>{
 match op{
  Op::Const{..}|Op::Phi{..}|Op::MapNew{..}|Op::BinaryNew{..}=>vec![],
  Op::Make{payload,..}=>payload.iter().copied().collect(),
  Op::Test{source,..}|Op::Extract{source,..}=>vec![*source],
  Op::Equal{left,right,..}|Op::Binary{left,right,..}=>vec![*left,*right],
  Op::Unary{value,..}=>vec![*value],
  Op::Call{args,..}|Op::CallUnit{args,..}=>args.clone(),
  Op::Record{fields,..}=>fields.clone(),
  Op::Field{source,..}=>vec![*source],
  Op::WithField{source,value,..}=>vec![*source,*value],
  Op::Array{elements,..}=>elements.clone(),
  Op::Index{source,index,..}=>vec![*source,*index],
  Op::WithIndex{source,index,value,..}=>vec![*source,*index,*value],
  Op::Slice{source,start,end,..}=>vec![*source,*start,*end],
  Op::Len{source,..}=>vec![*source],
  Op::TextConcat{left,right,..}|Op::BinaryConcat{left,right,..}=>vec![*left,*right],
  Op::TextSplice{source,start,end,replacement,..}=>vec![*source,*start,*end,*replacement],
  Op::TextTruncate{source,length,..}=>vec![*source,*length],
  Op::TextQuery{source,needle,..}=>vec![*source,*needle],
  Op::Clone{source,..}|Op::TextClone{source,..}|Op::VecFrom{source,..}|Op::VecClone{source,..}|
  Op::VecReverse{source,..}|
  Op::VecClear{source,..}|Op::VecPop{source,..}|Op::Capacity{source,..}=>vec![*source],
  Op::VecNew{capacity,..}=>vec![*capacity],
  Op::VecPush{source,value,..}=>vec![*source,*value],
  Op::VecInsert{source,index,value,..}=>vec![*source,*index,*value],
  Op::VecReserve{source,additional,..}=>vec![*source,*additional],
  Op::VecRemove{source,index,..}=>vec![*source,*index],
  Op::VecExtend{source,other,..}=>vec![*source,*other],
  Op::VecTruncate{source,length,..}=>vec![*source,*length],
  Op::VecSwap{source,left,right,..}=>vec![*source,*left,*right],
  Op::MapPut{source,key,value,..}=>vec![*source,*key,*value],
  Op::MapGet{source,key,..}|Op::MapRemove{source,key,..}=>vec![*source,*key],
  Op::BinaryPush{source,value,..}=>vec![*source,*value],
 }
}
fn destination(op:&Op)->Option<Reg>{
 match op{
  Op::Const{dest,..}|Op::Make{dest,..}|Op::Test{dest,..}|
  Op::Extract{dest,..}|Op::Equal{dest,..}|Op::Binary{dest,..}|
  Op::Unary{dest,..}|Op::Phi{dest,..}|Op::Call{dest,..}|
  Op::Record{dest,..}|Op::Field{dest,..}|Op::WithField{dest,..}=>Some(*dest),
  Op::Array{dest,..}|Op::Index{dest,..}|Op::WithIndex{dest,..}|
  Op::Slice{dest,..}|Op::Len{dest,..}|Op::TextConcat{dest,..}=>Some(*dest),
  Op::Clone{dest,..}|Op::TextClone{dest,..}|Op::VecNew{dest,..}|Op::VecFrom{dest,..}|
  Op::VecPush{dest,..}|Op::VecInsert{dest,..}|Op::VecReserve{dest,..}|
  Op::VecClear{dest,..}|Op::VecClone{dest,..}|Op::Capacity{dest,..}|
  Op::VecExtend{dest,..}|Op::VecTruncate{dest,..}|Op::VecReverse{dest,..}|
  Op::VecSwap{dest,..}|Op::TextSplice{dest,..}|Op::TextTruncate{dest,..}|
  Op::TextQuery{dest,..}|Op::MapNew{dest,..}|Op::MapPut{dest,..}|Op::MapGet{dest,..}|
  Op::BinaryNew{dest,..}|Op::BinaryPush{dest,..}|Op::BinaryConcat{dest,..}=>Some(*dest),
  // These operations have two outputs and are rejected before frame planning.
  Op::VecPop{..}|Op::VecRemove{..}|Op::MapRemove{..}=>None,
  Op::CallUnit{..}=>None,
 }
}
/// Rename only complete %r<decimal> SSA register tokens so the same
/// MIR register can be separately loaded and rewritten by many native
/// continuation cases without violating LLVM's function-wide SSA scope.
fn unique_registers(line:&str,step:usize)->String{
 let mut out=String::with_capacity(line.len()+16);
 let bytes=line.as_bytes();
 let mut i=0;
 while i<bytes.len(){
  if bytes[i]==b'%'&&i+2<bytes.len()&&bytes[i+1]==b'r'&&
    bytes[i+2].is_ascii_digit(){
   out.push_str(&format!("%step{step}_r"));
   i+=2;
   while i<bytes.len()&&bytes[i].is_ascii_digit(){
    out.push(bytes[i] as char);i+=1;
   }
  }else{
   let ch=line[i..].chars().next().expect("utf8 char");
   out.push(ch);i+=ch.len_utf8();
  }
 }
 out
}
struct Emitter<'a>{
 f:&'a Function,layout:&'a FrameLayout,plan:Plan,
 writer:Writer,scope:usize,
}
impl<'a> Emitter<'a>{
 fn new(f:&'a Function,layout:&'a FrameLayout)->Result<Self>{
  Ok(Self{f,layout,plan:plan(f)?,writer:Writer::new(),scope:0})
 }
 fn line(&mut self,s:impl Into<String>){self.writer.line(s);}
 fn label(&mut self,s:impl Into<String>){self.writer.label(s);}
 fn slot(&self,r:Reg)->Result<&Slot>{
  self.layout.registers.get(r.0)
   .ok_or_else(||CodegenError("native stackless SSA index out of bounds".into()))
 }
 fn pointer(&mut self,offset:usize,name:&str){
  self.line(format!("{name} = getelementptr i8, ptr %frame, i64 {offset}"));
 }
 fn load_at(&mut self,kind:&ValueShape,offset:usize,name:&str)->Result<()>{
  let pointer=format!("{name}_ptr");
  self.pointer(offset,&pointer);
  match kind{
   ValueShape::Text|ValueShape::HeapText|ValueShape::Vector(_)|ValueShape::Array(_,_)|ValueShape::Slice(_)|ValueShape::Map(_)|ValueShape::Binary=>return fail("native Actor continuation does not support array/slice/text/owned frames"),
   ValueShape::Struct{..}|ValueShape::Enum{..}=>return fail("native Actor continuation does not support struct/enum frames"),
   ValueShape::Bool=>{
    let byte=format!("{name}_byte");
    self.line(format!("{byte} = load i8, ptr {pointer}, align 1"));
    let valid=format!("{name}_valid");
    self.line(format!("{valid} = icmp ule i8 {byte}, 1"));
    let label=format!("{}_step{}_good",
     name.trim_start_matches('%'),self.scope);
    self.line(format!(
     "br i1 {valid}, label %{label}, label %actor_failure"
    ));
    self.label(label);
    self.line(format!("{name} = icmp eq i8 {byte}, 1"));
   }
   ValueShape::I64|ValueShape::U64=>{
    // Read canonical little-endian scalar bytes explicitly. LLVM's
    // native target endianness must never reinterpret persisted
    // continuation registers differently across platforms.
    let stem=name.trim_start_matches('%');
    let mut acc="0".to_owned();
    for byte in 0..8{
     let p=format!("%{stem}_p{byte}");
     self.line(format!("{p} = getelementptr i8, ptr {pointer}, i64 {byte}"));
     let raw=format!("%{stem}_raw{byte}");
     self.line(format!("{raw} = load i8, ptr {p}, align 1"));
     let wide=format!("%{stem}_wide{byte}");
     self.line(format!("{wide} = zext i8 {raw} to i64"));
     let part=if byte==0{wide}else{
      let shifted=format!("%{stem}_shift{byte}");
      self.line(format!("{shifted} = shl i64 {wide}, {}",8*byte));
      shifted
     };
     let next=if byte==7{name.to_owned()}else{
      format!("%{stem}_acc{byte}")
     };
     self.line(format!("{next} = or i64 {acc}, {part}"));
     acc=next;
    }
   }
   ValueShape::Option(_)|ValueShape::Result(_,_)=>self.line(format!(
    "{name} = load {}, ptr {pointer}, align 1",nested_llvm::ty(kind)?
   )),
  }
  Ok(())
 }
 fn store_at(&mut self,kind:&ValueShape,offset:usize,
  value:&str,unique:&str)->Result<()>{
  let ptr=format!("%{unique}_ptr");
  self.pointer(offset,&ptr);
  match kind{
   ValueShape::Text|ValueShape::HeapText|ValueShape::Vector(_)|ValueShape::Array(_,_)|ValueShape::Slice(_)|ValueShape::Map(_)|ValueShape::Binary=>return fail("native Actor continuation does not support array/slice/text/owned frames"),
   ValueShape::Struct{..}|ValueShape::Enum{..}=>return fail("native Actor continuation does not support struct/enum frames"),
   ValueShape::Bool=>{
    let byte=format!("%{unique}_byte");
    self.line(format!("{byte} = zext i1 {value} to i8"));
    self.line(format!("store i8 {byte}, ptr {ptr}, align 1"));
   }
   ValueShape::I64|ValueShape::U64=>{
    for byte in 0..8{
     let shifted=if byte==0{value.to_owned()}else{
      let temp=format!("%{unique}_shift{byte}");
      self.line(format!("{temp} = lshr i64 {value}, {}",8*byte));
      temp
     };
     let narrowed=format!("%{unique}_byte{byte}");
     self.line(format!("{narrowed} = trunc i64 {shifted} to i8"));
     let p=format!("%{unique}_p{byte}");
     self.line(format!("{p} = getelementptr i8, ptr {ptr}, i64 {byte}"));
     self.line(format!("store i8 {narrowed}, ptr {p}, align 1"));
    }
   }
   ValueShape::Option(_)|ValueShape::Result(_,_)=>self.line(format!(
    "store {} {value}, ptr {ptr}, align 1",nested_llvm::ty(kind)?
   )),
  }
  Ok(())
 }
 fn save_reg(&mut self,r:Reg,step:usize)->Result<()>{
  let slot=self.slot(r)?.clone();
  self.store_at(&slot.kind,slot.offset,&reg(r),
   &format!("save{step}_r{}",r.0))
 }
 fn transition(&mut self,pc:u32){
  self.line(format!("store i32 {pc}, ptr %pc_ptr, align 1"));
  self.line("br label %dispatch");
 }
 fn enter(&mut self,block:usize,step:usize,next:u32)->Result<()>{
  let mut phis=Vec::new();
  for op in &self.f.blocks[block].operations{
   let Op::Phi{dest,sources}=op else{break};
   phis.push((*dest,sources.clone()));
  }
  if phis.is_empty(){self.transition(next);return Ok(());}
  self.line(format!("%pred{step} = load i32, ptr %pred_ptr, align 1"));
  let mut incoming=BTreeMap::<usize,Vec<(Reg,Reg)>>::new();
  for (dest,sources) in &phis{
   for (predecessor,source) in sources{
    incoming.entry(predecessor.0).or_default().push((*dest,*source));
   }
  }
  let cases=incoming.keys().map(|p|
   format!("i32 {p}, label %phi{step}_from{p}")
  ).collect::<Vec<_>>().join(" ");
  self.line(format!(
   "switch i32 %pred{step}, label %actor_failure [ {cases} ]"
  ));
  for (pred,assignments) in incoming{
   self.label(format!("phi{step}_from{pred}"));
   // Load all old sources before changing ANY Phi destination.
   for (dest,source) in &assignments{
    let slot=self.slot(*source)?.clone();
    self.load_at(&slot.kind,slot.offset,
     &format!("%phi{step}_{pred}_old{}",dest.0))?;
   }
   for (dest,_) in &assignments{
    let slot=self.slot(*dest)?.clone();
    self.store_at(&slot.kind,slot.offset,
     &format!("%phi{step}_{pred}_old{}",dest.0),
     &format!("phi{step}_{pred}_save{}",dest.0))?;
   }
   self.transition(next);
  }
  Ok(())
 }
 fn operation(&mut self,block:usize,index:usize,step:usize,
  next:u32)->Result<()>{
  let op=self.f.blocks[block].operations[index].clone();
  if matches!(op,Op::Array{..}|Op::Index{..}|Op::WithIndex{..}|
     Op::Slice{..}|Op::Len{..}|Op::TextConcat{..}|Op::TextClone{..}|
     Op::VecNew{..}|Op::VecFrom{..}|Op::VecPush{..}|Op::VecInsert{..}|
     Op::VecReserve{..}|Op::VecClear{..}|Op::VecClone{..}|Op::VecPop{..}|
     Op::VecRemove{..}|Op::Capacity{..}|Op::Clone{..}|Op::VecExtend{..}|
     Op::VecTruncate{..}|Op::VecReverse{..}|Op::VecSwap{..}|Op::TextSplice{..}|
     Op::TextTruncate{..}|Op::TextQuery{..}|Op::MapNew{..}|Op::MapPut{..}|Op::MapGet{..}|
     Op::BinaryNew{..}|Op::BinaryPush{..}|Op::MapRemove{..}|Op::BinaryConcat{..}){
   return fail("native Actor continuation does not support array/slice/text operations");
  }
  if matches!(op,Op::Record{..}|Op::Field{..}|Op::WithField{..}){
   return fail("native Actor continuation does not support struct field operations");
  }
  if matches!(op,Op::Call{..}|Op::CallUnit{..}|Op::Phi{..}){
   return fail("native stackless does not allow calls or isolated Phi ops");
  }
  let operands=operands(&op);
  let mut seen=HashSet::new();
  let start=self.writer.lines.len();
  for r in operands{
   if seen.insert(r){
    let slot=self.slot(r)?.clone();
    self.load_at(&slot.kind,slot.offset,&format!("%step{step}_r{}",r.0))?;
   }
  }
  // Reuse the exact checked arithmetic and ADT emitters from the
  // synchronous compiler. Failure redirects to actor_failure and
  // leaves the current PC in an unfinished state.
  self.writer.recoverable=true;
  let signature=HashMap::new();
  self.writer.operation(self.f,&op,&signature)?;
  let dest=destination(&op).ok_or_else(||
   CodegenError("native resumable op is missing a destination".into())
  )?;
  self.save_reg(dest,step)?;
  for line in &mut self.writer.lines[start..]{
   *line=unique_registers(line,step);
  }
  self.transition(next);
  Ok(())
 }
 fn save_exit_value(&mut self,reg:Reg,slot:&Slot,step:usize,
  index:usize)->Result<()>{
  let input=self.slot(reg)?.clone();
  self.load_at(&input.kind,input.offset,
   &format!("%exit{step}_{index}_r{}",reg.0))?;
  self.store_at(&slot.kind,slot.offset,
   &format!("%exit{step}_{index}_r{}",reg.0),
   &format!("exit{step}_out{index}"))
 }
 fn exit(&mut self,block:usize,step:usize)->Result<()>{
  let term=self.f.blocks[block].exit.as_ref()
   .ok_or_else(||CodegenError("missing resumable MIR terminator".into()))?
   .clone();
  match term{
   Exit::Jump(to)=>{
    self.line(format!("store i32 {block}, ptr %pred_ptr, align 1"));
    self.transition(self.plan.entries[to.0]);
   }
   Exit::Branch{condition,yes,no}=>{
    let slot=self.slot(condition)?.clone();
    self.load_at(&slot.kind,slot.offset,&format!("%branch{step}"))?;
    self.line(format!("store i32 {block}, ptr %pred_ptr, align 1"));
    let chosen=format!("%nextpc{step}");
    self.line(format!(
     "{chosen} = select i1 %branch{step}, i32 {}, i32 {}",
     self.plan.entries[yes.0],self.plan.entries[no.0]
    ));
    self.line(format!("store i32 {chosen}, ptr %pc_ptr, align 1"));
    self.line("br label %dispatch");
   }
   Exit::ReturnCaptured{reply,values}=>{
    let mut index=0;
    if let (Some(r),Some(slot))=(reply,self.layout.output_reply.clone()){
     self.save_exit_value(r,&slot,step,index)?;index+=1;
    }
    if values.len()!=self.layout.output_state.len(){
     return fail("native stackless return has incomplete Actor captures");
    }
    let outputs=self.layout.output_state.clone();
    for (r,slot) in values.iter().zip(outputs.iter()){
     self.save_exit_value(*r,slot,step,index)?;
     index+=1;
    }
    self.line(format!("store i32 {PC_FINISHED}, ptr %pc_ptr, align 1"));
    self.line("store i32 2, ptr %status_ptr, align 1");
    self.line("ret i32 0");
   }
   Exit::Trap=>self.line("br label %actor_failure"),
   Exit::Return(_)|Exit::ReturnUnit=>
    return fail("native stackless Actor expects captured return"),
  }
  Ok(())
 }
 fn function(mut self)->Result<String>{
  let name=format!("ucell_stackless_{}",
   symbol(&self.f.name)?.trim_start_matches("ucell_")
  );
  self.writer.lines.push(format!(
   "define i32 @{name}(ptr %frame, ptr %fuel) {{"
  ));
  self.label("entry");
  // Header: magic:u64, pc:u32, predecessor:u32, status:u32.
  self.pointer(0,"%magic_ptr");
  self.pointer(8,"%pc_ptr");
  self.pointer(12,"%pred_ptr");
  self.pointer(16,"%status_ptr");
  self.line("%magic = load i64, ptr %magic_ptr, align 1");
  self.line(format!("%valid_magic = icmp eq i64 %magic, {FRAME_MAGIC}"));
  self.line("br i1 %valid_magic, label %header_status, label %invalid_frame");
  self.label("header_status");
  self.line("%status = load i32, ptr %status_ptr, align 1");
  self.line("%ready = icmp ule i32 %status, 1");
  self.line("br i1 %ready, label %dispatch, label %invalid_frame");
  self.label("dispatch");
  self.line("%pc = load i32, ptr %pc_ptr, align 1");
  let cases=self.plan.steps.iter().enumerate().map(|(index,_)|
   format!("i32 {}, label %step{}",index+1,index+1)
  ).collect::<Vec<_>>().join(" ");
  self.line(format!(
   "switch i32 %pc, label %invalid_frame [ {cases} ]"
  ));
  for i in 0..self.plan.steps.len(){
   let step=i+1;
   self.scope=step;
   self.label(format!("step{step}"));
   self.line(format!("%fuel{step} = load i32, ptr %fuel, align 1"));
   self.line(format!("%hasfuel{step} = icmp ne i32 %fuel{step}, 0"));
   self.line(format!(
    "br i1 %hasfuel{step}, label %execute{step}, label %yield"
   ));
   self.label(format!("execute{step}"));
   self.line(format!("%remaining{step} = sub i32 %fuel{step}, 1"));
   self.line(format!("store i32 %remaining{step}, ptr %fuel, align 1"));
   match self.plan.steps[i]{
    Step::Enter(block)=>self.enter(block,step,self.plan.next[i])?,
    Step::Op(block,op)=>self.operation(block,op,step,self.plan.next[i])?,
    Step::Exit(block)=>self.exit(block,step)?,
   }
   if self.writer.lines.len()>MAX_NATIVE_LINES{
    return fail("native stackless LLVM expansion exceeds instruction line budget");
   }
  }
  self.label("yield");
  self.line("store i32 1, ptr %status_ptr, align 1");
  self.line("ret i32 1");
  self.label("actor_failure");
  self.line(format!("store i32 {PC_FAILED}, ptr %pc_ptr, align 1"));
  self.line("store i32 3, ptr %status_ptr, align 1");
  self.line("ret i32 2");
  self.label("invalid_frame");
  self.line("ret i32 3");
  self.writer.lines.push("}".into());
  Ok(self.writer.lines.join("\n"))
 }
}
/// A standalone private native continuation module for one verified,
/// call-free, recoverable Actor Handler. It owns exactly one machine
/// entrypoint and can be linked into the same CodeImage as its metadata.
pub fn emit_function(f:&Function)->Result<NativeStateMachine>{
 let signature=HashMap::from([(f.name.clone(),f.signature.clone())]);
 nested::verify(f,&signature).map_err(|e|CodegenError(e.0))?;
 if !f.recoverable{
  return fail("native continuation requires Actor recoverable MIR");
 }
 if f.blocks.iter().any(|block|block.operations.iter()
   .any(|op|matches!(op,Op::Array{..}|Op::Index{..}|Op::WithIndex{..}|
     Op::Slice{..}|Op::Len{..}|Op::TextConcat{..}|Op::TextClone{..}|
     Op::VecNew{..}|Op::VecFrom{..}|Op::VecPush{..}|Op::VecInsert{..}|
     Op::VecReserve{..}|Op::VecClear{..}|Op::VecClone{..}|Op::VecPop{..}|
     Op::VecRemove{..}|Op::Capacity{..}|Op::Clone{..}|Op::VecExtend{..}|
     Op::VecTruncate{..}|Op::VecReverse{..}|Op::VecSwap{..}|Op::TextSplice{..}|
     Op::TextTruncate{..}|Op::TextQuery{..}|Op::MapNew{..}|Op::MapPut{..}|Op::MapGet{..}|
     Op::BinaryNew{..}|Op::BinaryPush{..}|Op::MapRemove{..}|Op::BinaryConcat{..}))){
  return fail("native Actor continuation does not support array/slice/text operations");
 }
 if f.blocks.iter().any(|block|block.operations.iter()
   .any(|op|matches!(op,Op::Record{..}|Op::Field{..}|Op::WithField{..}))){
  return fail("native Actor continuation does not support struct field operations");
 }
 if f.blocks.iter().any(|block|block.operations.iter()
   .any(|op|matches!(op,Op::Call{..}|Op::CallUnit{..}))){
  return fail("native stackless cannot suspend across external calls");
 }
 let layout=FrameLayout::for_function(f)?;
 let emitter=Emitter::new(f,&layout)?;
 let entry_pc=emitter.plan.entries.first().copied()
  .ok_or_else(||CodegenError("native stackless has no entry block".into()))?;
 let step_count=emitter.plan.steps.len();
 let func=emitter.function()?;
 let mut declarations=vec![
  "; ucell native stackless recursive MIR; frame is private and version-pinned".to_owned(),
 ];
 for kind in ["sadd","uadd","ssub","usub","smul","umul"]{
  declarations.push(format!(
   "declare {{ i64, i1 }} @llvm.{kind}.with.overflow.i64(i64,i64)"
  ));
 }
 declarations.push(func);
 let entry_symbol=format!("ucell_stackless_{}",
  symbol(&f.name)?.trim_start_matches("ucell_")
 );
 Ok(NativeStateMachine{
  entry_symbol,llvm_ir:declarations.join("\n")+"\n",
  layout,entry_pc,step_count,
 })
}

#[cfg(test)]
mod tests{
 use super::*;
 use ucellc_parser::parse;
 #[test]
 fn actor_continuation_layout_rejects_nominal_aggregate_frames(){
  let mut function=example();
  let record=ValueShape::Struct{
   name:"Point".into(),fields:vec![("x".into(),ValueShape::U64)],
  };
  for shape in [record.clone(),ValueShape::Enum{
    name:"Choice".into(),variants:vec![("Value".into(),Some(record.clone()))],
   },ValueShape::Option(Box::new(record))]{
   function.kinds[0]=shape;
   let error=FrameLayout::for_function(&function).unwrap_err();
   assert!(error.0.contains("does not support struct/enum frames"),"{error:?}");
  }
 }
 #[test]
 fn actor_continuation_layout_rejects_array_slice_and_text_frames(){
  let mut function=example();
  for shape in [ValueShape::Text,ValueShape::Array(Box::new(ValueShape::U64),0),
    ValueShape::Slice(Box::new(ValueShape::Bool)),ValueShape::Option(Box::new(ValueShape::Text))]{
   function.kinds[0]=shape;
   let error=FrameLayout::for_function(&function).unwrap_err();
   assert!(error.0.contains("array/slice/text frames"),"{error:?}");
  }
 }
 fn example()->Function{
  let src=r#"
   fn advance(n:u64,latest:Option<Result<u64,bool>>,limit:u64)
    ->Option<Result<u64,bool>>{
    while n<limit{
     n+=1;
     if n==3{continue;}
     latest=Some(Ok(n));
     if n==8{break;}
    }
    return latest;
   }
  "#;
  let ast=parse(src).unwrap();
  let captures=HashMap::from([(
   "advance".to_owned(),vec!["n".to_owned(),"latest".to_owned()]
  )]);
  nested::lower_with_captures(&ast,&captures).unwrap().remove(0)
 }
 #[test]
 fn native_stackless_switch_restarts_at_saved_pc_not_handler_start(){
  let func=example();
  let output=emit_function(&func).unwrap();
  assert!(output.llvm_ir.contains(
   "define i32 @ucell_stackless_advance(ptr %frame, ptr %fuel)"
  ));
  assert!(output.llvm_ir.contains("switch i32 %pc, label %invalid_frame"));
  assert!(output.llvm_ir.contains("ret i32 1"));
  assert!(output.llvm_ir.contains("br label %dispatch"));
  assert!(output.llvm_ir.contains("store i32 1, ptr %status_ptr"));
  assert!(output.llvm_ir.contains("store i32 2, ptr %status_ptr"));
  assert!(output.llvm_ir.contains("ret i32 0"));
  assert!(output.llvm_ir.contains("actor_failure:"));
  assert!(!output.llvm_ir.contains("call void @llvm.trap()"));
  assert!(output.step_count>func.blocks.len());
  assert_eq!(output.entry_pc,1);
 }
 #[test]
 fn native_stackless_resumes_recursive_values_with_true_phi_parallel_transfer(){
  let ir=emit_function(&example()).unwrap().llvm_ir;
  assert!(ir.contains("switch i32 %pred"));
  assert!(ir.contains("label %phi"));
  assert!(ir.contains("load [24 x i8], ptr"));
  assert!(ir.contains("store [24 x i8]"));
  assert!(ir.contains("%step"));
  assert!(ir.contains("insertvalue [24 x i8]"));
  assert!(ir.contains("load i32, ptr %fuel, align 1"));
  assert!(ir.contains("store i32 %remaining"));
  // No direct jump to the source entry on yield: each continuation
  // step leaves a persistent PC in the frame.
  assert!(!ir.contains("define i32 @main()"));
 }
 #[test]
 fn native_stackless_instructions_use_unique_ssa_names_across_steps(){
  let ir=emit_function(&example()).unwrap().llvm_ir;
  assert!(ir.contains("%step"));
  assert!(!ir.contains("%r0 = load"));
  assert!(!ir.contains("%r1 = load"));
  assert!(!ir.contains("ucell___nested_tail_"));
  assert!(!ir.contains("__nested_tail_"));
 }
 #[test]
 fn native_stackless_frame_layout_is_bounded_and_fingerprinted(){
  let func=example();
  let first=FrameLayout::for_function(&func).unwrap();
  let second=FrameLayout::for_function(&func).unwrap();
  assert_eq!(first,second);
  assert!(first.size>=FRAME_HEADER_SIZE);
  assert_eq!(first.output_state.len(),2);
  assert_eq!(first.output_state[0].kind,ValueShape::U64);
  assert!(matches!(first.output_state[1].kind,ValueShape::Option(_)));
  assert!(first.size<=MAX_STACKLESS_FRAME_BYTES);
  let mut different=func.clone();
  different.name.push_str("_changed");
  assert_ne!(first.fingerprint,FrameLayout::for_function(&different).unwrap().fingerprint);
 }
 #[test]
 fn native_stackless_rejects_helper_calls_and_non_actor_profiles(){
  let ast=parse("fn helper(v:u64)->u64{return v;} \
    fn run(v:u64)->u64{return helper(v);}"
  ).unwrap();
  let captures=HashMap::from([("run".into(),vec!["v".into()])]);
  let funcs=nested::lower_with_captures(&ast,&captures).unwrap();
  let caller=funcs.iter().find(|f|f.name=="run").unwrap();
  assert!(emit_function(caller).is_err());
  let helper=funcs.iter().find(|f|f.name=="helper").unwrap();
  assert!(emit_function(helper).is_err());
 }
 #[test]
 fn raw_bool_invalid_frame_and_native_math_failure_have_explicit_status(){
  let ast=parse("fn probe(n:u64,flag:bool)->bool{ \
   let v:u64=n/0;return flag;}"
  ).unwrap();
  let captures=HashMap::from([("probe".into(),vec!["n".into()])]);
  let f=nested::lower_with_captures(&ast,&captures).unwrap().remove(0);
  let ir=emit_function(&f).unwrap().llvm_ir;
  assert!(ir.contains("icmp ule i8"));
  assert!(ir.contains("icmp ne i64"));
  assert!(ir.contains("label %actor_failure"));
  assert!(ir.contains("ret i32 2"));
  assert!(ir.contains("ret i32 3"));
 }
}

//! Resumable, closed-world calls shared by Actor and async MIR machines.
//! Parent SSA frames remain pinned to the same CodeImage across yields.
use std::collections::HashMap;
use std::sync::Arc;
use ucell_code_lifetime::CodeImage;
use ucellc_mir::nested::{self,Function,Op,Reg,Signature};
use ucellc_mir::sum_layout::Value;
use crate::{Completed,Cursor,Fault,Machine,RegisterBudget,MAX_MANAGED_FRAME_BYTES};

pub const MAX_CALL_DEPTH:usize=128;
pub(crate) struct Parent{
 function:Arc<Function>,registers:Vec<Option<Value>>,cursor:Cursor,
 memory:Option<RegisterBudget>,destination:Option<Reg>,
 vectors:Option<Arc<ucellc_mir::vector_liveness::VectorPlan>>,
}
pub(crate) struct State{
 functions:Arc<HashMap<String,Arc<Function>>>,
 helper_vectors:Arc<HashMap<String,Option<Arc<ucellc_mir::vector_liveness::VectorPlan>>>>,
 parents:Vec<Parent>,bytes:usize,storage_bytes:usize,
}
/// Immutable, closed-world call metadata. Construction performs validation;
/// invocation still validates parameters and owns fresh registers/budgets.
#[derive(Clone)]
pub(crate) struct Prepared{
 function:Arc<Function>,functions:Arc<HashMap<String,Arc<Function>>>,
 vectors:Option<Arc<ucellc_mir::vector_liveness::VectorPlan>>,
 helper_vectors:Arc<HashMap<String,Option<Arc<ucellc_mir::vector_liveness::VectorPlan>>>>,
 needs_calls:bool,
 pub(crate) jit:Arc<crate::resumable_jit::Cache>,
}
impl Prepared{
 /// Compile exactly the synchronous graph reachable from this segment. Segment
 /// entry names and helpers belong to the same immutable source plan.
 pub(crate) fn compile_into(&mut self,cache:Arc<crate::resumable_jit::Cache>)->Result<(),Fault>{
  let mut pending=vec![self.function.as_ref()];let mut visited=std::collections::HashSet::new();
  while let Some(body)=pending.pop(){
   if !visited.insert(body.name.as_str()){continue;}
   let plan=self.helper_vectors.get(&body.name).and_then(Option::as_deref);
   cache.get(body,plan)?;
   for op in body.blocks.iter().flat_map(|b|&b.operations){
    if let Op::Call{name,..}|Op::CallUnit{name,..}=op{
     if crate::nif::parse_nif_callee(name).is_none(){if let Some(callee)=self.functions.get(name){pending.push(callee);}}
    }
   }
  }
  self.jit=cache;Ok(())
 }
}
fn invalid(message:impl Into<String>)->Fault{Fault::InvalidPlan(message.into())}
impl State{
 pub(crate) fn trace_shared(&self,domain:u64,roots:&mut crate::shared_resources::Edges){
  for parent in &self.parents{for(shape,value)in parent.function.kinds.iter().zip(&parent.registers){if let Some(value)=value{crate::shared_resources::trace(shape,value,domain,&mut roots.cells);crate::shared_resources::trace_refs(shape,value,&mut roots.refs);}}}
 }
 pub(crate) fn bytes(&self)->usize{self.bytes}
 pub(crate) fn clear(&mut self){self.parents.clear();self.bytes=0;self.storage_bytes=0;}
}
// Register counts and depth are bounded at admission (2048 slots, 128 frames).
fn register_storage(slots:usize)->usize{slots*(size_of::<Option<Value>>()+size_of::<usize>())}
impl Machine{
 pub(crate) fn diagnostic_locations(&self)->Vec<(String,usize,usize)>{
  let mut locations=Vec::new();
  if let Some(calls)=&self.calls{for parent in calls.parents.iter().skip(calls.parents.len().saturating_sub(63)){locations.push((crate::service_events::clipped(&parent.function.name,512),parent.cursor.block,parent.cursor.next_op));}}
  locations.push((crate::service_events::clipped(&self.function.name,512),self.cursor.block,self.cursor.next_op));locations
 }
 pub(crate) fn trace_shared(&self,domain:u64,roots:&mut crate::shared_resources::Edges){
  for(shape,value)in self.function.kinds.iter().zip(&self.registers){if let Some(value)=value{crate::shared_resources::trace(shape,value,domain,&mut roots.cells);crate::shared_resources::trace_refs(shape,value,&mut roots.refs);}}
  if let Some(calls)=&self.calls{calls.trace_shared(domain,roots);}
 }
 /// Only continuation bookkeeping is allowed here. Computational operations
 /// must have a compiled checkpoint; there is no interpreter fallback.
 pub(crate) fn native_control_step(&mut self,owned_host:bool)->Result<Option<Completed>,Fault>{
  if !self.cursor.entered{self.enter()?;return Ok(None);}
  let function=Arc::clone(&self.function);let block=&function.blocks[self.cursor.block];
  match block.operations.get(self.cursor.next_op){
   Some(Op::Call{dest,name,args}) if ucellc_llvm::nested_llvm::checkpoints::host_call(&block.operations[self.cursor.next_op])=>{self.begin_call(name,args,Some(*dest))?;Ok(None)},
   Some(Op::CallUnit{name,args}) if ucellc_llvm::nested_llvm::checkpoints::host_call(&block.operations[self.cursor.next_op])=>{self.begin_call(name,args,None)?;Ok(None)},
   Some(_) if owned_host=>self.step_pinned(&function),
   Some(_)=>Err(invalid("native computation checkpoint missing; fallback disabled")),
   None=>self.exit(block.exit.as_ref().ok_or_else(||invalid("native block has no terminator"))?),
  }
 }
 pub(crate) fn native_install(&mut self,registers:&[Reg],values:Vec<Value>,count:usize)->Result<(),Fault>{
  if registers.len()!=values.len(){return Err(invalid("native checkpoint result count differs"));}
  for(reg,value)in registers.iter().zip(values){self.write(*reg,value)?;}
  self.cursor.next_op=self.cursor.next_op.checked_add(count).ok_or_else(||invalid("native cursor overflow"))?;Ok(())
 }
 pub(crate) fn live_register_bytes(&self)->Result<usize,Fault>{
  self.memory.as_ref().map(|memory|memory.live).ok_or_else(||invalid("missing register memory accounting"))
 }
 pub(crate) fn register_bytes(&self,reg:Reg)->Result<usize,Fault>{
  if self.registers.get(reg.0).is_none_or(Option::is_none){return Err(invalid("unavailable budget operand"));}
  self.memory.as_ref().and_then(|memory|memory.costs.get(reg.0)).copied()
   .ok_or_else(||invalid("missing register memory accounting"))
 }
 pub(crate) fn managed_memory_bytes(&self)->Result<usize,Fault>{
  let mut bytes=self.memory.as_ref().map_or(0,|memory|memory.live)
   .checked_add(register_storage(self.registers.len())).ok_or(Fault::MemoryExceeded)?;
  if let Some(calls)=&self.calls{
   bytes=bytes.checked_add(calls.bytes).and_then(|v|v.checked_add(calls.storage_bytes)).ok_or(Fault::MemoryExceeded)?;
  }
  Ok(bytes)
 }
 pub(crate) fn with_functions(
  code:Arc<CodeImage>,function:Arc<Function>,
  functions:Arc<HashMap<String,Arc<Function>>>,parameters:&[Value],
 )->Result<Self,Fault>{
  Self::with_functions_profile(code,function,functions,parameters,false)
 }
 pub(crate) fn with_output_functions_owned(code:Arc<CodeImage>,function:Arc<Function>,functions:Arc<HashMap<String,Arc<Function>>>,parameters:Vec<Value>)->Result<Self,Fault>{
  let mut prepared=Self::prepare_functions(function,functions,true)?;
  prepared.jit=Arc::new(crate::resumable_jit::Cache::with_segments([prepared.function.name.clone()]));
  Self::with_prepared_functions_owned(code,&prepared,parameters)
 }
 fn with_functions_profile(code:Arc<CodeImage>,function:Arc<Function>,functions:Arc<HashMap<String,Arc<Function>>>,parameters:&[Value],output:bool)->Result<Self,Fault>{
  let prepared=Self::prepare_functions(function,functions,output)?;
  Self::with_prepared_functions(code,&prepared,parameters)
 }
 pub(crate) fn prepare_functions(function:Arc<Function>,functions:Arc<HashMap<String,Arc<Function>>>,output:bool)->Result<Prepared,Fault>{
  let _profile=crate::perf::Span::new(crate::perf::Stage::MachineVerify);
  if functions.is_empty()||functions.len()>1024{return Err(invalid("call program exceeds 1..=1024 functions"));}
  if functions.get(&function.name).is_none_or(|registered|registered.as_ref()!=function.as_ref()){
   return Err(invalid("call entry differs from its registered function"));
  }
  let reserved=nested::intrinsic_signatures();
  let mut signatures:HashMap<String,Signature>=if output{reserved.clone()}else{nested::value_intrinsic_signatures()};
  signatures.extend(functions.iter().map(|(name,function)|(name.clone(),function.signature.clone())));
  for (name,body) in functions.iter(){
   if name!=&body.name||reserved.contains_key(name){return Err(invalid("invalid/reserved call function name"));}
   crate::frame_budget(&body.kinds)?;
   nested::verify(body,&signatures).map_err(|error|invalid(error.0))?;
   for operation in body.blocks.iter().flat_map(|block|&block.operations){
    if let Op::Call{name,..}|Op::CallUnit{name,..}=operation{
     if output&&ucellc_async_mir::owned::is_print(name)||ucellc_mir::codecs::is_builtin(name){continue;}
     let callee=functions.get(name).ok_or_else(||invalid(format!("unresolved helper {name}")))?;
     if callee.recoverable||!callee.captures.is_empty(){
      return Err(invalid("ordinary helpers cannot invoke an Actor capture entry"));
     }
    }
   }
  }
  let needs_calls=function.blocks.iter().flat_map(|block|&block.operations)
   .any(|operation|matches!(operation,Op::Call{..}|Op::CallUnit{..}));
  let vectors=ucellc_mir::vector_liveness::VectorPlan::build(&function,None).map(Arc::new);
  let helper_vectors=Arc::new(functions.iter().map(|(name,body)|{
   let plan=if name==&function.name{vectors.clone()}else{ucellc_mir::vector_liveness::VectorPlan::build(body,None).map(Arc::new)};
   (name.clone(),plan)
  }).collect());
  Ok(Prepared{function,functions,vectors,helper_vectors,needs_calls,jit:Arc::default()})
 }
 pub(crate) fn with_prepared_functions(code:Arc<CodeImage>,prepared:&Prepared,parameters:&[Value])->Result<Self,Fault>{
  Self::with_prepared_functions_owned(code,prepared,parameters.to_vec())
 }
 pub(crate) fn with_prepared_functions_owned(code:Arc<CodeImage>,prepared:&Prepared,parameters:Vec<Value>)->Result<Self,Fault>{
  let mut machine=Self::frame_owned(code,Arc::clone(&prepared.function),&HashMap::new(),parameters,prepared.function.recoverable,true)?;
  machine.vectors=prepared.vectors.clone();
  machine.jit=Some(Arc::clone(&prepared.jit));
  if prepared.needs_calls{machine.calls=Some(State{functions:Arc::clone(&prepared.functions),helper_vectors:Arc::clone(&prepared.helper_vectors),parents:Vec::new(),bytes:0,storage_bytes:0});}
  Ok(machine)
 }
 pub fn call_depth(&self)->usize{1+self.calls.as_ref().map_or(0,|calls|calls.parents.len())}
 pub(crate) fn begin_call(&mut self,name:&str,args:&[Reg],destination:Option<Reg>)->Result<(),Fault>{
  if ucellc_mir::codecs::is_builtin(name){return self.value_builtin(name,args,destination);}
  if let Some((module,function))=crate::nif::parse_nif_callee(name){
   let available=MAX_MANAGED_FRAME_BYTES.saturating_sub(self.managed_memory_bytes()?);
   return self.call_nif(module,function,args,destination,available);
  }
  let calls=self.calls.as_ref().ok_or_else(||invalid("helper calls need an admitted call program"))?;
  if calls.parents.len()+1>=MAX_CALL_DEPTH{return Err(Fault::InvalidValue("resumable call depth exceeds 128".into()));}
  let function=Arc::clone(calls.functions.get(name).ok_or_else(||invalid("helper is not registered"))?);
  if function.recoverable||!function.captures.is_empty(){return Err(invalid("helper must have ordinary returns"));}
  let mut bytes=calls.bytes.checked_add(self.memory.as_ref().map_or(0,|memory|memory.live))
   .ok_or_else(||invalid("call stack memory overflow"))?;
  // Check the complete child copy before cloning any argument.
  for reg in args{
   bytes=bytes.checked_add(self.register_bytes(*reg)?)
    .filter(|total|*total<=MAX_MANAGED_FRAME_BYTES).ok_or_else(||invalid("call stack exceeds 64 MiB logical values"))?;
  }
  if args.len()!=function.parameters.len(){return Err(invalid("helper parameter count mismatch"));}
  // The closed call graph verifies argument types at admission. Copy into the
  // final slots directly and account for the actual capacity of each snapshot.
  let (registers,memory)=Self::argument_registers(&function,args.iter().map(|reg|self.read(*reg)),true)?;
  let child_vectors=calls.helper_vectors.get(name).cloned().flatten();
  self.cursor.next_op+=1;
  let parent=Parent{
   function:std::mem::replace(&mut self.function,function),
   registers:std::mem::replace(&mut self.registers,registers),
   cursor:std::mem::replace(&mut self.cursor,Cursor{block:0,next_op:0,entered:false,predecessor:None}),
   memory:self.memory.replace(memory),destination,
   vectors:std::mem::replace(&mut self.vectors,child_vectors),
  };
  let calls=self.calls.as_mut().unwrap();
  calls.bytes+=parent.memory.as_ref().map_or(0,|memory|memory.live);
  calls.storage_bytes+=register_storage(parent.registers.len());
  calls.parents.push(parent);Ok(())
 }
 pub(crate) fn call_nif(&mut self,module:&str,function:&str,args:&[Reg],dest:Option<Reg>,available:usize)->Result<(),Fault>{
  let values=args.iter().map(|&reg|crate::nif::Argument::from_value(self.read_ref(reg)?));
  let limit=available.saturating_sub(if dest.is_some(){std::mem::size_of::<Value>()}else{0});
  let result=crate::nif::invoke_bounded(module,function,values,limit)?;
  match (dest,result){
   (Some(reg),Some(value))=>self.write(reg,value)?,
   (None,None)=>{},
   _=>return Err(invalid("host result does not match its declaration")),
  }
  self.cursor.next_op+=1;Ok(())
 }
 pub(crate) fn value_builtin(&mut self,name:&str,args:&[Reg],destination:Option<Reg>)->Result<(),Fault>{
  if ucellc_mir::heap_codec::is_builtin(name){
   let prepared=ucellc_mir::heap_codec::prepared(name).map_err(Fault::InvalidValue)?;
   return self.heap_builtin(&prepared,args,destination);
  }
  let signature=nested::value_intrinsic_signature(name).ok_or_else(||invalid("unknown value intrinsic"))?;
  self.execute_value_builtin(&signature,args,destination,|values|ucellc_mir::codecs::execute(name,values))
 }
 pub(crate) fn heap_builtin(&mut self,prepared:&ucellc_mir::heap_codec::Prepared,args:&[Reg],destination:Option<Reg>)->Result<(),Fault>{
  self.execute_value_builtin(prepared.signature(),args,destination,|values|prepared.execute_lazy(values))
 }
 pub(super) fn execute_value_builtin(&mut self,signature:&Signature,args:&[Reg],destination:Option<Reg>,
  execute:impl FnOnce(&[&Value])->Result<Value,String>)->Result<(),Fault>{
  let destination=destination.ok_or_else(||invalid("value intrinsic needs a result"))?;
  if signature.result.as_ref()!=self.function.kinds.get(destination.0)||args.len()!=signature.parameters.len(){return Err(invalid("value intrinsic signature mismatch"));}
  let values=args.iter().map(|reg|self.read_ref(*reg)).collect::<Result<Vec<_>,_>>()?;
  for(value,shape)in values.iter().zip(&signature.parameters){shape.validate_value(value).map_err(|error|invalid(error.0))?;}
  let value=execute(&values).map_err(Fault::InvalidValue)?;
  self.write(destination,value)?;self.cursor.next_op+=1;Ok(())
 }
 pub(crate) fn return_ordinary(&mut self,value:Option<Value>)->Result<Option<Completed>,Fault>{
  match (&self.function.signature.result,&value){
   (None,None)=>{},(Some(shape),Some(value))=>shape.validate_value(value).map_err(|error|invalid(error.0))?,
   _=>return Err(invalid("ordinary return does not match its signature")),
  }
  let parent=self.calls.as_mut().and_then(|calls|{
   let parent=calls.parents.pop()?;
   calls.bytes-=parent.memory.as_ref().map_or(0,|memory|memory.live);
   calls.storage_bytes-=register_storage(parent.registers.len());Some(parent)
  });
  let Some(parent)=parent else{return Ok(Some(Completed{reply:value,state:Vec::new()}));};
  // Drop child values before installing the caller and its result.
  self.registers.clear();
  self.function=parent.function;self.registers=parent.registers;
  self.cursor=parent.cursor;self.memory=parent.memory;self.vectors=parent.vectors;
  match (parent.destination,value){
   (Some(destination),Some(value))=>self.write(destination,value)?,
   (None,None)=>{},
   _=>return Err(invalid("helper call/return presence mismatch")),
  }
  Ok(None)
 }
 pub(crate) fn step_pinned(&mut self,function:&Arc<Function>)->Result<Option<Completed>,Fault>{
  if !Arc::ptr_eq(function,&self.function){return Err(invalid("instruction pin differs from active function"));}
  if !self.cursor.entered{self.enter()?;return Ok(None);}
  // Pin immutable code while registers/call frames change. Borrowing the Op
  // avoids cloning its variadic operands, names and aggregate constants at
  // every interpreter step (the operation still owns any result copies).
  let block=function.blocks.get(self.cursor.block).ok_or_else(||invalid("unknown call block"))?;
  if let Some(operation)=block.operations.get(self.cursor.next_op){
   match operation{
    Op::Call{dest,name,args}=>self.begin_call(name,args,Some(*dest))?,
    Op::CallUnit{name,args}=>self.begin_call(name,args,None)?,
    Op::Record{dest,fields} if !self.function.recoverable&&self.cursor.next_op+1==block.operations.len()
     &&matches!(block.exit,Some(nested::Exit::Return(ret)) if ret==*dest)=>{self.record_return(*dest,fields)?;self.cursor.next_op+=1;},
    other=>{let moved=self.vectors.as_ref().is_some_and(|v|v.moves_update_source(self.cursor.block,self.cursor.next_op));self.operation_moving(other,moved)?;self.cursor.next_op+=1;},
   }
   Ok(None)
  }else{
   let exit=block.exit.as_ref().ok_or_else(||invalid("unterminated call block"))?;
   self.exit(exit)
  }
 }
}

#[cfg(test)]
mod admission_tests {
 use super::*;
 #[test]
 fn preparation_rejects_register_layouts_before_creating_frames(){
  let ast=ucellc_parser::parse("fn entry(value:i64)->i64{return value;}").unwrap();
  let mut functions=nested::lower_with_captures(&ast,&HashMap::new()).unwrap();
  let mut body=functions.remove(0);let first=body.kinds.len();body.kinds.resize(2049,ucellc_mir::sum_layout::ValueShape::I64);
  for index in first..body.kinds.len(){body.blocks[0].operations.push(Op::Const{dest:Reg(index),value:Value::I64(0)});}
  let function=Arc::new(body);let signatures=HashMap::from([(function.name.clone(),function.signature.clone())]);
  nested::verify(&function,&signatures).unwrap();
  let functions=Arc::new(HashMap::from([(function.name.clone(),Arc::clone(&function))]));
  let failure=Machine::prepare_functions(function,functions,false).err();
  assert!(matches!(&failure,Some(Fault::InvalidPlan(message)) if message.contains("too many registers")),"{failure:?}");
 }
}

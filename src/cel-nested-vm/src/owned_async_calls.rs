//! Async parent frames and captured output share one Frame budget and image.
//! Enter/return are iterative: source recursion never recurses on Rust's stack.
use super::*;
fn bytes(values:&[Value])->Result<usize,Error>{
 values.iter().try_fold(0usize,|total,value|total.checked_add(crate::eval::logical_value_bytes(value)?).ok_or(Error::MemoryExceeded))
}
impl Frame{
 pub(super) fn ancestor_bytes(&self)->Result<usize,Error>{
  self.output.len().checked_add(self.parent_bytes).ok_or(Error::MemoryExceeded)
 }
 fn memory(&mut self,memory:usize)->Result<(),Error>{
  if memory>self.options.max_memory_bytes.min(crate::MAX_MANAGED_FRAME_BYTES){return Err(Error::MemoryExceeded);}
  self.stats.peak_memory_bytes=self.stats.peak_memory_bytes.max(memory);Ok(())
 }
 pub(super) fn enter_async(&mut self,plan:Arc<OwnedPlan>)->Result<(),Error>{
  self.check_control()?;
  if self.parents.len()+1>=self.options.max_depth.min(crate::call_stack::MAX_CALL_DEPTH){return Err(Error::DepthExceeded);}
  let request=self.request.as_ref().ok_or(Error::RequestNotTaken)?;
  let waiting=self.waiting.as_ref().ok_or(Error::NotWaiting)?;
  if plan.parameters().len()!=request.arguments.len()||plan.result()!=request.result_shape.as_deref(){
   return Err(Error::Plan("async call parameters/result differ".into()));
  }
  for (shape,value) in plan.parameters().iter().zip(&request.arguments){shape.validate_value(value).map_err(|e|Error::ReplyType(e.0))?;}
  let loading=values_budget(request.arguments.iter())?;
  let storage=plan.segments()[0].function.kinds.len()*(std::mem::size_of::<Option<Value>>()+std::mem::size_of::<usize>());
  let carry_bytes=bytes(&waiting.carry)?;
  let parent_size=carry_bytes.checked_add(std::mem::size_of::<Parent>()).ok_or(Error::MemoryExceeded)?;
  let memory=self.ancestor_bytes()?.checked_add(parent_size)
   .and_then(|total|total.checked_add(bytes(&request.arguments).ok()?.checked_mul(2)?))
   .and_then(|total|total.checked_add(storage)).ok_or(Error::MemoryExceeded)?;
  self.memory(memory)?;self.charge(loading)?;
  let request=self.request.take().unwrap();let waiting=self.waiting.take().unwrap();
  let buffers=self.spare_buffers.take().unwrap_or_default();
  let machine=make_machine(Arc::clone(&self.code),&plan,0,request.arguments,self.executable.as_deref(),buffers)?;
  let invocation=fresh_invocation()?;self.check_control()?;
  self.parent_bytes=self.parent_bytes.checked_add(parent_size).ok_or(Error::MemoryExceeded)?;
  self.parents.push(Parent{plan:std::mem::replace(&mut self.plan,plan),segment:self.segment,
   invocation:self.invocation,ordinal:self.ordinal,waiting,bytes:parent_size});
  self.prepared_segments=self.executable.as_ref().and_then(|exe|exe.machines.get(self.plan.name()).cloned());
  self.segment=0;self.invocation=invocation;self.ordinal=0;self.machine=Some(machine.into());
  self.stats.max_depth=self.stats.max_depth.max(self.parents.len()+1);Ok(())
 }
 pub(super) fn return_async(&mut self,reply:Option<Value>)->Result<(),Error>{
  self.recycle_machine();
  let parent=self.parents.pop().ok_or_else(||Error::Plan("async parent missing".into()))?;
  self.parent_bytes-=parent.bytes;
  self.plan=parent.plan;self.segment=parent.segment;self.invocation=parent.invocation;self.ordinal=parent.ordinal;
  self.prepared_segments=self.executable.as_ref().and_then(|exe|exe.machines.get(self.plan.name()).cloned());
  let ticket=parent.waiting.ticket;self.waiting=Some(parent.waiting);self.request=None;
  self.resume_inner(ticket,reply,false)
 }
 pub(super) fn capture_print(&mut self,name:&str,args:&[nested::Reg])->Result<(),Error>{
  let [reg]=args else{return Err(Error::Plan("print requires one argument".into()));};
  let machine=self.machine.as_ref().ok_or_else(||Error::Plan("print machine missing".into()))?;
  let value=machine.registers.get(reg.0).and_then(Option::as_ref).ok_or_else(||Error::Plan("print value missing".into()))?;
  let formatted;
  let data=match (name,value){
   ("print",Value::Text(text))=>text.as_bytes(),
   ("print_i64",Value::I64(number))=>{formatted=number.to_string();formatted.as_bytes()},
   ("print_u64",Value::U64(number))=>{formatted=number.to_string();formatted.as_bytes()},
   ("print_bool",Value::Bool(value))=>if *value{b"1"}else{b"0"},
   _=>return Err(Error::Plan("captured print type mismatch".into())),
  };
  let used=self.output_used.checked_add(data.len()).ok_or(Error::OutputExceeded)?;
  if used>self.options.max_output_bytes{if let Some(shared)=&self.options.shared{shared.fail(Fault::OutputExceeded);}return Err(Error::OutputExceeded);}
  let memory=self.ancestor_bytes()?.checked_add(machine.managed_memory_bytes()?)
   .and_then(|bytes|bytes.checked_add(data.len())).ok_or(Error::MemoryExceeded)?;
  if memory>self.options.max_memory_bytes.min(crate::MAX_MANAGED_FRAME_BYTES){return Err(Error::MemoryExceeded);}
  self.options.charge_output(data.len())?;
  self.output.try_reserve_exact(data.len()).map_err(|_|Error::MemoryExceeded)?;self.output.extend_from_slice(data);
  self.output_used=used;self.stats.peak_memory_bytes=self.stats.peak_memory_bytes.max(memory);Ok(())
 }
 pub(super) fn merge_jit_output(&mut self,bytes:&[u8])->Result<(),Error>{
  if bytes.is_empty(){return Ok(());}
  let used=self.output_used.checked_add(bytes.len()).ok_or(Error::OutputExceeded)?;
  if used>self.options.max_output_bytes{
   self.options.fail_output_exceeded();
   return Err(Error::OutputExceeded);
  }
  self.options.charge_output(bytes.len())?;
  self.output.try_reserve_exact(bytes.len()).map_err(|_|Error::MemoryExceeded)?;
  self.output.extend_from_slice(bytes);
  self.output_used=used;
  Ok(())
 }
}

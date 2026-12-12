//! Textual LLVM AOT backend for typed scalar MIR.
//! Supports i64/bool locals, CFG branches/loops and checked arithmetic.
//! Safe-point poll markers are NOT runtime preemption until linked to a
//! stackless budget/yield continuation ABI. Actor/async are rejected.
use std::collections::{HashMap,HashSet};
pub mod tagged_llvm;
pub mod nested_llvm;
pub mod nested_resume_llvm;
use celc_mir::{
 lower_functions,verify,BinaryOp,Instruction,MirFunction,Register,
 Terminator,ValueType
};
use celc_parser::Program;
use celc_parser::bitwise::Bitwise;

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct CodegenError(pub String);
type Result<T>=std::result::Result<T,CodegenError>;
fn fail<T>(message:impl Into<String>)->Result<T>{Err(CodegenError(message.into()))}

pub(crate) const NUMERIC_PRINT_HELPERS:&str=r#"define internal void @.cel.print.u64(i64 %value) {
entry:
  %buf = alloca [24 x i8], align 1
  br label %loop
loop:
  %cur = phi i64 [ %value, %entry ], [ %q, %loop ]
  %len = phi i64 [ 0, %entry ], [ %next_len, %loop ]
  %q = udiv i64 %cur, 10
  %r = urem i64 %cur, 10
  %r8 = trunc i64 %r to i8
  %digit = add i8 %r8, 48
  %slot = getelementptr inbounds [24 x i8], ptr %buf, i64 0, i64 %len
  store i8 %digit, ptr %slot, align 1
  %next_len = add i64 %len, 1
  %more = icmp ne i64 %q, 0
  br i1 %more, label %loop, label %emit
emit:
  %idx = phi i64 [ %next_len, %loop ], [ %prev, %emit ]
  %prev = sub i64 %idx, 1
  %p = getelementptr inbounds [24 x i8], ptr %buf, i64 0, i64 %prev
  %ch = load i8, ptr %p, align 1
  %wide = zext i8 %ch to i32
  call i32 @putchar(i32 %wide)
  %rem = icmp ne i64 %prev, 0
  br i1 %rem, label %emit, label %done
done:
  ret void
}
define internal void @.cel.print.i64(i64 %value) {
entry:
  %neg = icmp slt i64 %value, 0
  br i1 %neg, label %minus, label %positive
minus:
  call i32 @putchar(i32 45)
  %abs = sub i64 0, %value
  call void @.cel.print.u64(i64 %abs)
  ret void
positive:
  call void @.cel.print.u64(i64 %value)
  ret void
}
define internal void @.cel.print.bool(i1 %value) {
entry:
  %ch = select i1 %value, i32 49, i32 48
  call i32 @putchar(i32 %ch)
  ret void
}"#;

const CSTR_PRINT_HELPER:&str=r#"define internal void @.cel.print.cstr(ptr %str) {
entry:
  br label %loop
loop:
  %idx = phi i64 [ 0, %entry ], [ %next, %emit ]
  %p = getelementptr inbounds i8, ptr %str, i64 %idx
  %ch = load i8, ptr %p, align 1
  %done_cond = icmp eq i8 %ch, 0
  br i1 %done_cond, label %done, label %emit
emit:
  %wide = zext i8 %ch to i32
  call i32 @putchar(i32 %wide)
  %next = add i64 %idx, 1
  br label %loop
done:
  ret void
}"#;
fn bitwise_opcode(operator:Bitwise,signed:bool)->&'static str{
 match operator{
  Bitwise::And=>"and",Bitwise::Xor=>"xor",Bitwise::Or=>"or",
  Bitwise::Left=>"shl",Bitwise::Right if signed=>"ashr",Bitwise::Right=>"lshr",
 }
}
fn symbol(name:&str)->Result<String>{
 if name.is_empty()||!name.is_ascii()||
 !name.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_')||
 name.as_bytes()[0].is_ascii_digit(){
  return fail(format!("LLVM backend rejects non-C identifier: {name}"));
 }
 Ok(format!("cel_{name}"))
}
fn ty(kind:&ValueType)->&'static str{
 match kind{
  ValueType::I64|ValueType::U64=>"i64",
  ValueType::Bool=>"i1",
  // NUL-terminated UTF-8 constant storage. Opaque pointer: the byte
  // payload never enters an integer register or a struct layout.
  ValueType::Text=>"ptr",
 }
}
/// Renders a UTF-8 payload as an LLVM `c"..."` constant. Printable ASCII
/// passes through; quotes, backslashes and every non-ASCII byte are
/// escaped so the payload can never terminate the constant early or
/// introduce a raw NUL. The terminating NUL is appended here.
fn llvm_c_string(value:&str)->String{
 let mut out=String::from("c\"");
 for byte in value.as_bytes(){
  match byte{
   b'\\'=>out.push_str("\\5C"),
   b'"'=>out.push_str("\\22"),
   0x20..=0x7e=>out.push(*byte as char),
   _=>out.push_str(&format!("\\{byte:02X}")),
  }
 }
 out.push_str("\\00\"");
 out
}
#[derive(Clone,Debug)]
struct Signature{
 params:Vec<ValueType>,
 result:Option<ValueType>,
}
struct Emitter{
 lines:Vec<String>,
 next:usize,
 actor_state:Option<usize>,
 /// Module-level NUL-terminated text constants, in emission order.
 /// Registers hold only a pointer into this storage.
 strings:Vec<String>,
 /// LLVM symbol of the function currently being emitted. Text constant
 /// names are derived from it so two functions can never collide.
 string_prefix:String,
}
impl Emitter{
 fn new()->Self{Self{lines:Vec::new(),next:0,actor_state:None,
  strings:Vec::new(),string_prefix:String::new()}}
 fn line(&mut self,line:impl Into<String>){
  self.lines.push(format!("  {}",line.into()));
 }
 fn label(&mut self,name:impl Into<String>){
  self.lines.push(format!("{}:",name.into()));
 }
 fn temporary(&mut self)->String{
  let name=format!("%tmp{}",self.next);self.next+=1;name
 }
 fn register(reg:Register)->String{format!("%r{}",reg.0)}
 fn slot(slot:usize)->String{format!("%slot{slot}")}
 fn guard_trap(&mut self,condition:&str){
  let id=self.next;self.next+=1;
  self.line(format!("br i1 {condition}, label %trap{id}, label %ok{id}"));
  self.label(format!("trap{id}"));
  if self.actor_state.is_some(){
   // Trapping inside native Guest would kill the long-running Host.
   self.line("ret i32 3");
  }else{
   self.line("call void @llvm.trap()");
   self.line("unreachable");
  }
  self.label(format!("ok{id}"));
 }
 fn checked(&mut self,opcode:&str,dest:&str,lhs:&str,rhs:&str){
  let pair=self.temporary();
  self.line(format!(
   "{pair} = call {{ i64, i1 }} @llvm.{opcode}.with.overflow.i64(i64 {lhs}, i64 {rhs})"
  ));
  self.line(format!("{dest} = extractvalue {{ i64, i1 }} {pair}, 0"));
  let overflow=self.temporary();
  self.line(format!("{overflow} = extractvalue {{ i64, i1 }} {pair}, 1"));
  self.guard_trap(&overflow);
 }
 fn checked_divide(
  &mut self,operator:&str,dest:&str,lhs:&str,rhs:&str,unsigned:bool
 ){
  if unsigned{
   let zero=self.temporary();
   self.line(format!("{zero} = icmp eq i64 {rhs}, 0"));
   self.guard_trap(&zero);
   let op=if operator=="/"{"udiv"}else{"urem"};
   self.line(format!("{dest} = {op} i64 {lhs}, {rhs}"));
   return;
  }
  let zero=self.temporary();
  self.line(format!("{zero} = icmp eq i64 {rhs}, 0"));
  let min=self.temporary();
  self.line(format!("{min} = icmp eq i64 {lhs}, -9223372036854775808"));
  let neg=self.temporary();
  self.line(format!("{neg} = icmp eq i64 {rhs}, -1"));
  let overflow=self.temporary();
  self.line(format!("{overflow} = and i1 {min}, {neg}"));
  let invalid=self.temporary();
  self.line(format!("{invalid} = or i1 {zero}, {overflow}"));
  self.guard_trap(&invalid);
  let op=if operator=="/"{"sdiv"}else{"srem"};
  self.line(format!("{dest} = {op} i64 {lhs}, {rhs}"));
 }
 fn binary(
  &mut self,kind:BinaryOp,dest:&str,lhs:&str,rhs:&str,
  operand_ty:&str,unsigned:bool
 )->Result<()>{
  match kind{
   BinaryOp::AddChecked=>self.checked(if unsigned{"uadd"}else{"sadd"},dest,lhs,rhs),
   BinaryOp::SubtractChecked=>self.checked(if unsigned{"usub"}else{"ssub"},dest,lhs,rhs),
   BinaryOp::MultiplyChecked=>self.checked(if unsigned{"umul"}else{"smul"},dest,lhs,rhs),
   BinaryOp::DivideChecked=>self.checked_divide("/",dest,lhs,rhs,unsigned),
   BinaryOp::RemainderChecked=>self.checked_divide("%",dest,lhs,rhs,unsigned),
   BinaryOp::Bits(operator)=>{
    if operator.is_shift(){
     let invalid=self.temporary();
     self.line(format!("{invalid} = icmp uge i64 {rhs}, 64"));
     self.guard_trap(&invalid);
    }
    self.line(format!("{dest} = {} i64 {lhs}, {rhs}",bitwise_opcode(operator,!unsigned)));
   }
   BinaryOp::Equal=>self.line(format!(
    "{dest} = icmp eq {operand_ty} {lhs}, {rhs}")),
   BinaryOp::NotEqual=>self.line(format!(
    "{dest} = icmp ne {operand_ty} {lhs}, {rhs}")),
   BinaryOp::Less=>self.line(format!("{dest} = icmp {}lt i64 {lhs}, {rhs}",if unsigned{"u"}else{"s"})),
   BinaryOp::LessEqual=>self.line(format!("{dest} = icmp {}le i64 {lhs}, {rhs}",if unsigned{"u"}else{"s"})),
   BinaryOp::Greater=>self.line(format!("{dest} = icmp {}gt i64 {lhs}, {rhs}",if unsigned{"u"}else{"s"})),
   BinaryOp::GreaterEqual=>self.line(format!("{dest} = icmp {}ge i64 {lhs}, {rhs}",if unsigned{"u"}else{"s"})),
   BinaryOp::LogicalAnd|BinaryOp::LogicalOr=>{
    return fail("short-circuit logic must be CFG lowered before LLVM");
   }
  }
  Ok(())
 }
 fn instruction(
  &mut self,ir:&MirFunction,op:&Instruction,
  signatures:&HashMap<String,Signature>
 )->Result<()>{
  match op{
   Instruction::ConstantI64{dest,value}=>{
    self.line(format!("{} = add i64 0, {value}",Self::register(*dest)));
   }
   Instruction::ConstantU64{dest,value}=>{
    self.line(format!("{} = add i64 0, {}",Self::register(*dest),*value as i64));
   }
   Instruction::ConstantBool{dest,value}=>{
    self.line(format!("{} = icmp eq i1 {}, 1",
     Self::register(*dest),if *value{1}else{0}));
   }
   Instruction::ConstantText{dest,value}=>{
    let id=self.strings.len();
    self.strings.push(value.clone());
    let bytes=value.len()+1;
    self.line(format!(
     "{} = getelementptr inbounds [{} x i8], ptr @{}.str{id}, i64 0, i64 0",
     Self::register(*dest),bytes,self.string_prefix));
   }
   Instruction::Read{dest,slot}=>{
    self.line(format!("{} = load {}, ptr {}",Self::register(*dest),
     ty(&ir.slots[slot.0]),Self::slot(slot.0)));
   }
   Instruction::Write{slot,src}=>{
    self.line(format!("store {} {}, ptr {}",
     ty(&ir.slots[slot.0]),Self::register(*src),Self::slot(slot.0)));
   }
   Instruction::UnaryNegateChecked{dest,src}=>{
    self.checked("ssub",&Self::register(*dest),"0",&Self::register(*src));
   }
   Instruction::BitNot{dest,src}=>self.line(format!(
    "{} = xor i64 {}, -1",Self::register(*dest),Self::register(*src)
   )),
   Instruction::Not{dest,src}=>{
    self.line(format!("{} = xor i1 {}, true",
     Self::register(*dest),Self::register(*src)));
   }
   Instruction::Binary{dest,op,lhs,rhs}=>{
    let kind=ir.register_types.get(lhs.0)
     .ok_or_else(||CodegenError("invalid MIR source register".into()))?;
    self.binary(*op,&Self::register(*dest),
     &Self::register(*lhs),&Self::register(*rhs),ty(kind),
     *kind==ValueType::U64)?;
   }
   Instruction::Call{dest,name,args}=>{
    let signature=signatures.get(name)
     .ok_or_else(||CodegenError(format!("undefined call target: {name}")))?;
    if signature.params.len()!=args.len(){
     return fail(format!("wrong number of arguments for {name}"));
    }
    let result=signature.result
     .ok_or_else(||CodegenError(format!("void call target cannot be expression: {name}")))?;
    if ir.register_types.get(dest.0)!=Some(&result){
     return fail(format!("incorrect return type in call to {name}"));
    }
    for (reg,expected) in args.iter().zip(signature.params.iter()){
     if ir.register_types.get(reg.0)!=Some(expected){
      return fail(format!("incorrect argument type in call to {name}"));
     }
    }
    let values=args.iter().zip(signature.params.iter())
     .map(|(reg,kind)|format!("{} {}",ty(kind),Self::register(*reg)))
     .collect::<Vec<_>>().join(", ");
    self.line(format!("{} = call {} @{}({values})",
     Self::register(*dest),ty(&result),symbol(name)?));
   }
   Instruction::CallUnit{name,args}=>{
    let signature=signatures.get(name)
     .ok_or_else(||CodegenError(format!("undefined void call target: {name}")))?;
    if signature.result.is_some()||signature.params.len()!=args.len(){
     return fail(format!("invalid void function call signature: {name}"));
    }
    for (reg,expected) in args.iter().zip(signature.params.iter()){
     if ir.register_types.get(reg.0)!=Some(expected){
      return fail(format!("incorrect void call argument type: {name}"));
     }
    }
    let values=args.iter().zip(signature.params.iter())
     .map(|(reg,kind)|format!("{} {}",ty(kind),Self::register(*reg)))
     .collect::<Vec<_>>().join(", ");
    // Built-in output. Uses @putchar-backed internal helpers rather than
    // @printf so Windows MSVC UCRT links cleanly without legacy_stdio_definitions.
    match name.as_str(){
     "print"=>{self.line(format!("call void @.cel.print.cstr({values})"));return Ok(());}
     "print_i64"=>{self.line(format!("call void @.cel.print.i64({values})"));return Ok(());}
     "print_u64"=>{self.line(format!("call void @.cel.print.u64({values})"));return Ok(());}
     "print_bool"=>{self.line(format!("call void @.cel.print.bool({values})"));return Ok(());}
     _=>{}
    }
    self.line(format!("call void @{}({values})",symbol(name)?));
   }
   Instruction::PollBudget=>{
    // A finite per-call loop budget is enforced even without stackless
    // continuation lowering. Exhaustion traps instead of monopolizing a
    // scheduler thread. The budget is per function invocation, not per Actor.
    let remaining=self.temporary();
    self.line(format!("{remaining} = load i64, ptr %cel_budget"));
    let exhausted=self.temporary();
    self.line(format!("{exhausted} = icmp eq i64 {remaining}, 0"));
    self.guard_trap(&exhausted);
    let updated=self.temporary();
    self.line(format!("{updated} = sub i64 {remaining}, 1"));
    self.line(format!("store i64 {updated}, ptr %cel_budget"));
   }
  }
  Ok(())
 }
 fn function(&mut self,ir:&MirFunction,signatures:&HashMap<String,Signature>)
  ->Result<String>{
  verify(ir).map_err(|e|CodegenError(e.message))?;
  let native_state=self.actor_state;
  let output=if native_state.is_some(){"i32"}
   else{ir.result.as_ref().map(ty).unwrap_or("void")};
  let name=symbol(&ir.name)?;
  let mut params=ir.parameter_slots.iter().enumerate()
   .map(|(i,slot)|format!("{} %arg{i}",
    if native_state.is_some(){"i64"}else{ty(&ir.slots[slot.0])}))
   .collect::<Vec<_>>();
  if let Some(fields)=native_state{
   for i in 0..(fields+usize::from(ir.result.is_some())){
    params.push(format!("ptr %out{i}"));
   }
  }
  let params=params.join(", ");
  self.string_prefix=name.clone();
  self.lines.push(format!("define {output} @{name}({params}) {{"));
  for block in &ir.blocks{
   self.label(format!("bb{}",block.id.0));
   if block.id.0==0{
    self.line("%cel_budget = alloca i64");
    self.line("store i64 1000000, ptr %cel_budget");
    for (i,slot_ty) in ir.slots.iter().enumerate(){
     self.line(format!("{} = alloca {}",Self::slot(i),ty(slot_ty)));
    }
    for (i,slot) in ir.parameter_slots.iter().enumerate(){
     if native_state.is_some()&&ir.slots[slot.0]==ValueType::Bool{
      let flag=self.temporary();
      self.line(format!("{flag} = icmp ne i64 %arg{i}, 0"));
      self.line(format!("store i1 {flag}, ptr {}",Self::slot(slot.0)));
     }else{
      self.line(format!("store {} %arg{i}, ptr {}",
       ty(&ir.slots[slot.0]),Self::slot(slot.0)));
     }
    }
   }
   for instruction in &block.instructions{
    self.instruction(ir,instruction,signatures)?;
   }
   match block.terminator.as_ref().ok_or_else(||
    CodegenError("unterminated MIR block".into()))?{
    Terminator::Return(value) if native_state.is_some()=>{
     let fields=native_state.expect("actor mode");
     // Compute all state and reply values within native scalar MIR.
     // Failed checked arithmetic branches RETURN WITHOUT STORES.
     for i in 0..fields{
      let slot=ir.parameter_slots[i];
      let kind=ir.slots[slot.0];
      let loaded=self.temporary();
      self.line(format!("{loaded} = load {}, ptr {}",
       ty(&kind),Self::slot(slot.0)));
      let scalar=if kind==ValueType::Bool{
       let wide=self.temporary();
       self.line(format!("{wide} = zext i1 {loaded} to i64"));
       wide
      }else{loaded};
      self.line(format!("store i64 {scalar}, ptr %out{i}"));
     }
     if let Some(reg)=value{
      let kind=ir.result.ok_or_else(||CodegenError(
       "native Actor result type missing".into()))?;
      let input=Self::register(*reg);
      let scalar=if kind==ValueType::Bool{
       let wide=self.temporary();
       self.line(format!("{wide} = zext i1 {input} to i64"));
       wide
      }else{input};
      self.line(format!("store i64 {scalar}, ptr %out{fields}"));
     }
     self.line("ret i32 0");
    }
    Terminator::Return(Some(reg))=>{
     let kind=ir.result.as_ref().ok_or_else(||CodegenError("unexpected return".into()))?;
     self.line(format!("ret {} {}",ty(kind),Self::register(*reg)));
    }
    Terminator::Return(None)=>self.line("ret void"),
    Terminator::Jump(id)=>self.line(format!("br label %bb{}",id.0)),
    Terminator::Branch{condition,then_block,else_block}=>{
     self.line(format!("br i1 {}, label %bb{}, label %bb{}",
      Self::register(*condition),then_block.0,else_block.0));
    }
    Terminator::Trap=>{
     if native_state.is_some(){self.line("ret i32 3");}
     else{
      self.line("call void @llvm.trap()");
      self.line("unreachable");
     }
    }
   }
  }
  self.lines.push("}".into());
  // Text constants are module-level, so they must precede the body.
  let mut module=String::new();
  for (id,value) in self.strings.iter().enumerate(){
   module.push_str(&format!(
    "@{}.str{id} = private unnamed_addr constant [{} x i8] {}\n",
    self.string_prefix,value.len()+1,llvm_c_string(value)));
  }
  module.push_str(&self.lines.join("\n"));
  Ok(module)
 }
}

/// Emits a synchronous scalar Actor body, not the GuestV1 C ABI.
/// The Rust Guest wrapper owns the canonical wire/state buffers.
/// FFI input and output cells use i64 bit patterns (bool is 0/1).
/// Error paths return 3 instead of trapping the entire Host.
pub fn emit_actor_core(ir:&MirFunction,state_fields:usize)->Result<String>{
 if state_fields>ir.parameter_slots.len(){
  return fail("invalid Actor state parameter count");
 }
 if ir.blocks.iter().flat_map(|b|b.instructions.iter())
  .any(|instruction|matches!(instruction,Instruction::Call{..})){
  return fail("Actor core cannot contain unverified calls");
 }
 let mut emitter=Emitter::new();
 emitter.actor_state=Some(state_fields);
 let body=emitter.function(ir,&HashMap::new())?;
 let declarations=[
  "; native Actor scalar core; canonical GuestV1 remains in Rust shim",
  "declare void @llvm.trap()",
  "declare { i64, i1 } @llvm.sadd.with.overflow.i64(i64,i64)",
  "declare { i64, i1 } @llvm.ssub.with.overflow.i64(i64,i64)",
  "declare { i64, i1 } @llvm.smul.with.overflow.i64(i64,i64)",
  "declare { i64, i1 } @llvm.uadd.with.overflow.i64(i64,i64)",
  "declare { i64, i1 } @llvm.usub.with.overflow.i64(i64,i64)",
  "declare { i64, i1 } @llvm.umul.with.overflow.i64(i64,i64)",
 ];
 Ok(format!("{}\n{body}\n",declarations.join("\n")))
}
/// Complete scalar .cer -> AST -> typed MIR -> LLVM textual IR path.
/// Actual native binary generation remains delegated to clang.
pub fn emit_ir(program:&Program)->Result<String>{
 if celc_mir::needs_recursive_values(program){return nested_llvm::emit_ir(program);}
 if !program.types.is_empty(){return nested_llvm::emit_ir(program);}
 // Recursive nested sums use an explicit native value-SSA profile
 // rather than being passed through shallow tagged or scalar ABI.
 // Detect nested signatures AND nested local declarations before
 // specializing templates; this keeps existing shallow cases stable.
 fn nested_type(ty:&celc_parser::Type)->bool{
  fn has_sum(ty:&celc_parser::Type)->bool{
   matches!(ty.name.as_str(),"Option"|"Result")||
    ty.arguments.iter().any(has_sum)
  }
  matches!(ty.name.as_str(),"Option"|"Result")&&
   ty.arguments.iter().any(has_sum)
 }
 fn nested_body(body:&[celc_parser::Statement])->bool{
  use celc_parser::Statement;
  body.iter().any(|statement|match statement{
   Statement::Let{ty,..}=>ty.as_ref().is_some_and(nested_type),
   Statement::Block(body)|Statement::While{body,..}=>nested_body(body),
   Statement::For{..}=>true,
   Statement::If{then_body,else_body,..}=>{
    nested_body(then_body)||nested_body(else_body)
   }
   Statement::Match{arms,..}=>arms.iter().any(|a|nested_body(&a.body)),
   _=>false,
  })
 }
 let has_nested=program.items.iter().any(|item|match item{
  celc_parser::Item::Function(f)=>f.output.as_ref().is_some_and(nested_type)||
   f.params.iter().any(|p|nested_type(&p.ty))||nested_body(&f.body),
  celc_parser::Item::Actor(_)=>false,
 });
 if has_nested{
  return nested_llvm::emit_ir(program);
 }
 // A compilation unit containing shallow tagged sums uses the distinct,
 // explicitly typed aggregate MIR/LLVM profile. Never reinterpret
 // Option/Result as scalar register values or sentinel integers.
 // The original tagged-native dispatcher still owns shallow
 // scalar/sum/unit calls. Recursive sums now use their own private
 // byte-array SSA/LLVM profile; neither backend supports Actor/async,
 // foreign ABIs or cross-CodeImage aggregate layouts yet.
 let tagged=program.items.iter().any(|item|matches!(item,
  celc_parser::Item::Function(function) if
   function.output.as_ref().is_some_and(|ty|
    matches!(ty.name.as_str(),"Option"|"Result"))||
   function.params.iter().any(|p|
    matches!(p.ty.name.as_str(),"Option"|"Result"))
 ));
 if tagged{
  return tagged_llvm::emit_ir(program);
 }
 let functions=lower_functions(program)
  .map_err(|error|CodegenError(error.message))?;
 let mut signatures=HashMap::new();
 let mut unique=HashSet::new();
 // Built-in output, mirrored from scalar MIR. It has no cel_ symbol;
 // CallUnit lowers it to libc printf instead of a generated definition.
 signatures.insert("print".to_string(),Signature{
  params:vec![ValueType::Text],result:None,
 });
 signatures.insert("print_i64".to_string(),Signature{
  params:vec![ValueType::I64],result:None,
 });
 signatures.insert("print_u64".to_string(),Signature{
  params:vec![ValueType::U64],result:None,
 });
 signatures.insert("print_bool".to_string(),Signature{
  params:vec![ValueType::Bool],result:None,
 });
 for function in &functions{
  if !unique.insert(function.name.clone()){return fail("duplicate function");}
  symbol(&function.name)?;
  signatures.insert(function.name.clone(),Signature{
   params:function.parameter_slots.iter()
    .map(|slot|function.slots[slot.0]).collect(),
   result:function.result,
  });
 }
 let Some(main)=functions.iter().find(|f|f.name=="main") else{
  return fail("missing main function");
 };
 if !main.parameter_slots.is_empty(){return fail("main cannot have parameters");}
 let mut out=vec![
  "; cel early MIR/LLVM i64/u64/bool prototype".into(),
  "declare void @llvm.trap()".into(),
  "declare { i64, i1 } @llvm.sadd.with.overflow.i64(i64,i64)".into(),
  "declare { i64, i1 } @llvm.ssub.with.overflow.i64(i64,i64)".into(),
  "declare { i64, i1 } @llvm.smul.with.overflow.i64(i64,i64)".into(),
  "declare { i64, i1 } @llvm.uadd.with.overflow.i64(i64,i64)".into(),
  "declare { i64, i1 } @llvm.usub.with.overflow.i64(i64,i64)".into(),
  "declare { i64, i1 } @llvm.umul.with.overflow.i64(i64,i64)".into(),
  "declare i32 @putchar(i32)".into(),
  CSTR_PRINT_HELPER.into(),
  NUMERIC_PRINT_HELPERS.into(),
 ];
 for function in &functions{
  out.push(Emitter::new().function(function,&signatures)?);
 }
 out.push("define i32 @main() {".into());
 out.push("entry:".into());
 match main.result{
  None=>{
   out.push("  call void @cel_main()".into());
   out.push("  ret i32 0".into());
  }
  Some(ValueType::Text)=>{
   return fail("main cannot return Text: process exit status must be an integer");
  }
  Some(ValueType::Bool)=>{
   out.push("  %result = call i1 @cel_main()".into());
   out.push("  %status = zext i1 %result to i32".into());
   out.push("  ret i32 %status".into());
  }
  Some(ValueType::I64|ValueType::U64)=>{
   out.push("  %result = call i64 @cel_main()".into());
   out.push("  %status = trunc i64 %result to i32".into());
   out.push("  ret i32 %status".into());
  }
 }
 out.push("}".into());
 Ok(out.join("\n")+"\n")
}
#[cfg(test)]
mod tests{
 use super::*;
 use celc_parser::parse;
 #[test]
 fn dispatcher_routes_nested_sum_parameters_and_returns_to_real_native_arrays(){
  let source=
   "fn pass(value:Option<Result<u64,bool>>)->Option<Result<u64,bool>>{return value;} \
    fn main()->Option<Result<u64,bool>>{return pass(Some(Ok(7)));}";
  let ir=emit_ir(&parse(source).unwrap()).unwrap();
  assert!(ir.contains("define [24 x i8] @cel_pass([24 x i8] %r0)"),"{ir}");
  assert!(ir.contains("call [24 x i8] @cel_pass("),"{ir}");
  assert!(ir.contains("insertvalue [24 x i8]"),"{ir}");
 }
 #[test]
 fn dispatcher_keeps_shallow_sum_native_abi_without_packing_as_byte_arrays(){
  let ir=emit_ir(&parse(
   "fn main()->Result<i64,bool>{return Ok(7);}"
  ).unwrap()).unwrap();
  assert!(ir.contains("define { i8, i64 } @cel_main()"),"{ir}");
  assert!(!ir.contains("define [16 x i8] @cel_main()"),"{ir}");
 }

 #[test]
 fn max_u64_compiles_through_scalar_mir_to_native_i64_bit_pattern(){
  let ast=parse("fn main()->u64{n:u64=18446744073709551615;case n of 18446744073709551615 -> begin return n; end; _ -> begin return 0; end end}").unwrap();
  let ir=emit_ir(&ast).unwrap();
  // Native LLVM represents both i64 and u64 as 64-bit i64 values.
  // The scalar emitter uses the signed spelling -1 for the same
  // 0xffff_ffff_ffff_ffff bit pattern, never truncates at parse time.
  assert!(ir.contains("add i64 0, -1"),"{ir}");
  assert!(ir.contains("icmp eq i64"),"{ir}");
  assert!(ir.contains("define i32 @main()"),"{ir}");
 }
 #[test]
 fn match_lowering_reuses_llvm_branch_and_equality_primitives(){
  let source="fn main()->i64 { v:i64=5; case v of 3 -> begin return 30; end; 5 -> begin return 50; end; _ -> begin return 0; end end }";
  let ir=emit_ir(&parse(source).unwrap()).unwrap();
  assert!(ir.contains("icmp eq i64"));
  assert!(ir.matches("br i1").count()>=2);
  assert!(ir.contains("ret i64"));
 }
 #[test]
 fn match_boolean_exhaustiveness_does_not_need_default_arm(){
  let source="fn main()->i64 { case true of false -> begin return 0; end; true -> begin return 1; end end }";
  let ir=emit_ir(&parse(source).unwrap()).unwrap();
  assert!(ir.contains("icmp eq i1"));
  assert!(ir.contains("br i1"));
 }
 #[test]
 fn integer_constraint_keeps_typed_llvm_monomorphs_and_rejects_bool(){
  let good="fn double<T:Integer>(x:T)->T{return x+x;} \
    fn main()->i64{return double(6);}";
  let ir=emit_ir(&parse(good).unwrap()).unwrap();
  assert!(ir.contains("define i64 @cel___cel_mono_double__i64"));
  assert!(ir.contains("call i64 @cel___cel_mono_double__i64"));
  let bad="fn double<T:Integer>(x:T)->T{return x;} \
    fn main()->bool{return double(true);}";
  assert!(emit_ir(&parse(bad).unwrap()).is_err());
 }
 #[test]
 fn unit_function_statement_compiles_to_llvm_void_call(){
  let source="fn noop(value:i64) { x:i64=value; } \
    fn main()->i64 { noop(7); return 0; }";
  let llvm=emit_ir(&parse(source).unwrap()).unwrap();
  assert!(llvm.contains("define void @cel_noop(i64 %arg0)"));
  assert!(llvm.contains("call void @cel_noop(i64 %r"));
  assert!(emit_ir(&parse(
   "fn noop() {} fn main()->i64 { return noop(); }"
  ).unwrap()).is_err());
 }
 #[test]
 fn generics_compile_to_distinct_typed_native_llvm_symbols(){
  let source="fn identity<T>(value:T)->T { return value; } \
    fn choose(b:bool)->bool{return identity(b);} \
    fn add(x:i64)->i64{return identity(x);} \
    fn main()->i64{return add(7);}";
  let ir=emit_ir(&parse(source).unwrap()).unwrap();
  assert!(ir.contains("define i64 @cel___cel_mono_identity__i64(i64 %arg0)"));
  assert!(ir.contains("define i1 @cel___cel_mono_identity__bool(i1 %arg0)"));
  assert!(ir.contains("call i64 @cel___cel_mono_identity__i64"));
  assert!(ir.contains("call i1 @cel___cel_mono_identity__bool"));
  assert!(!ir.contains("define i64 @cel_identity("));
 }
 #[test]
 fn generic_nested_calls_generate_once_and_preserve_real_llvm_calling_abi(){
  let source="fn id<T>(x:T)->T{return x;} \
    fn main()->i64 {return id(id(17));}";
  let ir=emit_ir(&parse(source).unwrap()).unwrap();
  assert_eq!(ir.matches("define i64 @cel___cel_mono_id__i64").count(),1);
  assert_eq!(ir.matches("call i64 @cel___cel_mono_id__i64").count(),2);
 }
 #[test]
 fn generic_conflicts_fail_before_native_emission(){
  let source="fn same<T>(a:T,b:T)->T{return a;} \
    fn main()->i64 {return same(9,true);}";
  assert!(emit_ir(&parse(source).unwrap()).is_err());
 }
 #[test]
 fn cfg_and_checked_operators(){
  let ast=parse("fn main()->i64 { n:i64=0; while n < 3 { n += 1; } return n-3; }").unwrap();
  let ir=emit_ir(&ast).unwrap();
  assert!(ir.contains("br i1"));
  assert!(ir.contains("@llvm.sadd.with.overflow.i64"));
  assert!(ir.contains("ptr %cel_budget"));
  assert!(ir.contains("define i32 @main()"));
 }
 #[test]
 fn unsigned_ops_use_unsigned_overflow_and_ordering(){
  let ast=parse("fn main()->u64 { n:u64=5; n+=6; if n>10  -> begin  return n;  end;   _ -> begin  return 0;  end end  }").unwrap();
  let ir=emit_ir(&ast).unwrap();
  assert!(ir.contains("@llvm.uadd.with.overflow.i64"));
  assert!(ir.contains("icmp ugt i64"));
 }
 #[test]
 fn rejects_actor_codegen(){
  let program=parse("actor Counter { state { n:i64=0 } }").unwrap();
  assert!(emit_ir(&program).is_err());
 }

 #[test]
 fn emits_boolean_i1_function_abi_and_main_conversion(){
  let program=parse("fn invert(flag:bool)->bool { return not flag; } fn main()->bool { return true; }").unwrap();
  let llvm=emit_ir(&program).unwrap();
  assert!(llvm.contains("define i1 @cel_invert(i1 %arg0)"));
  assert!(llvm.contains("store i1 %arg0, ptr %slot0"));
  assert!(llvm.contains("%result = call i1 @cel_main()"));
  assert!(llvm.contains("%status = zext i1 %result to i32"));
 }
 #[test]
 fn rejects_boolean_callee_when_scalar_call_mir_is_untyped_i64(){
  let program=parse("fn invert(flag:bool)->bool { return not flag; } fn main()->i64 { return invert(1); }").unwrap();
  assert!(emit_ir(&program).is_err());
 }

 #[test]
 fn typed_calls_emit_exact_boolean_and_unsigned_llvm_signatures(){
  let a=parse("fn invert(flag:bool)->bool { return not flag; } fn main()->bool { return invert(true); }").unwrap();
  let llvm=emit_ir(&a).unwrap();
  assert!(llvm.contains("call i1 @cel_invert(i1 %r"));
  let b=parse("fn twice(n:u64)->u64 { return n+n; } fn main()->u64 { return twice(3); }").unwrap();
  let llvm=emit_ir(&b).unwrap();
  assert!(llvm.contains("call i64 @cel_twice(i64 %r"));
  assert!(llvm.contains("define i64 @cel_twice(i64 %arg0)"));
 }

 #[test]
 fn actor_native_core_returns_error_status_not_host_fatal_trap(){
  use celc_parser::Item;
  let source="actor Bank { state { funds:u64=3, enabled:bool=true } on Add(n:u64)->u64 { if state.enabled  -> begin  state.funds += n;  end end  return state.funds; } }";
  let ast=parse(source).unwrap();
  let Item::Actor(actor)=&ast.items[0] else{panic!()};
  let mir=celc_mir::lower_actor_handler(actor,&actor.handlers[0]).unwrap();
  let core=emit_actor_core(&mir,2).unwrap();
  assert!(core.contains("define i32 @cel_actor_Bank_Add_core(i64 %arg0, i64 %arg1, i64 %arg2, ptr %out0, ptr %out1, ptr %out2)"));
  assert!(core.contains("ret i32 3"));
  assert!(core.contains("ret i32 0"));
  assert!(core.contains("icmp ne i64 %arg1, 0"));
  assert!(!core.contains("call void @llvm.trap()"));
 }
 #[test]
 fn text_output_uses_owned_heap_length_and_preserves_zero_bytes(){
  let ir=emit_ir(&parse(
   "fn main()->i64{ print(\"hi\"); return 0; }"
  ).unwrap()).unwrap();
  assert!(ir.contains("@.cel.heap.alloc(i64 2, i64 2,"),"{ir}");
  assert!(ir.contains("call i32 @putchar"),"{ir}");
 }
 #[test]
 fn text_constants_never_collide_between_functions(){
  let ir=emit_ir(&parse(
   "fn a(){ print(\"one\"); } fn b(){ print(\"two\"); } \
    fn main()->i64{ a(); b(); return 0; }"
  ).unwrap()).unwrap();
  assert!(ir.contains("define void @cel_a()"),"{ir}");
  assert!(ir.contains("define void @cel_b()"),"{ir}");
  assert_eq!(ir.matches("call i32 @putchar").count(),2,"{ir}");
 }
 #[test]
 fn main_returning_text_is_rejected_by_the_entry_shim(){
  let err=emit_ir(&parse("fn main()->String{ return \"x\"; }").unwrap()).unwrap_err();
  assert!(err.0.contains("main cannot return String"),"{err:?}");
 }
}

#[cfg(test)]
mod const_table_native_tests{
 use super::*;
 #[test]
 fn emits_standalone_native_dense_sparse_and_atom_tables(){
  let source=r#"
struct Item{n:i64}
fn dense(x:i64)->Item{case x of 0->Item{n:1};1->Item{n:2};2->Item{n:3};3->Item{n:4};4->Item{n:5};5->Item{n:6};6->Item{n:7};7->Item{n:8};_->Item{n:0} end}
fn sparse(x:i64)->Item{case x of 0->Item{n:1};100->Item{n:2};200->Item{n:3};300->Item{n:4};400->Item{n:5};500->Item{n:6};600->Item{n:7};700->Item{n:8};_->Item{n:0} end}
fn atom_lookup(x:atom)->Item{case x of 'a'->Item{n:1};'b'->Item{n:2};'c'->Item{n:3};'d'->Item{n:4};'e'->Item{n:5};'f'->Item{n:6};'g'->Item{n:7};'h'->Item{n:8};_->Item{n:0} end}
fn main()->i64{return dense(1).n+sparse(700).n+atom_lookup('c').n;}
"#;
  let ast=celc_parser::parse(source).unwrap();let ir=emit_ir(&ast).unwrap();
  assert_eq!(ir.matches("define private i64 @.__cel_const_table_").count(),3);
  assert!(ir.contains(".keybytes"));assert!(ir.contains(".values"));
 }
}

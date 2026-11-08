//! Executable LLVM AOT for bounded, dynamically constructed recursive
//! Option/Result values. A private intra-image [N x i8] value ABI is
//! used; it is NOT stable for FFI, reload across CodeImages or C calls.
//! Each checked extract dynamically proves the selected variant before
//! reading any payload bytes. Unsupported nested sizes fail closed.
use std::collections::HashMap;
use ucellc_mir::nested::{self,Function,Signature,Op,Exit,Reg,Binary,Unary};
use ucellc_mir::sum_layout::{ValueShape,Value,SumVariant};
use ucellc_parser::Program;
use super::{CodegenError,Result,fail,symbol};
const MAX_NATIVE_INLINE_SIZE:usize=256;
/// An individual nested Make/Extract expands into one LLVM operation
/// per inline byte. Bound the resulting LLVM text, not only the MIR
/// operation count, to avoid adversarial compile-time memory growth.
const MAX_NATIVE_IR_LINES:usize=250_000;
pub(super) fn size(shape:&ValueShape)->Result<usize>{
 let size=shape.layout().map_err(|e|CodegenError(e.0))?.size;
 if size>MAX_NATIVE_INLINE_SIZE{
  return fail("recursive native inline type exceeds 256-byte codegen limit");
 }
 Ok(size)
}
pub(super) fn ty(shape:&ValueShape)->Result<String>{
 Ok(match shape{
  ValueShape::I64|ValueShape::U64=>"i64".into(),
  ValueShape::Bool=>"i1".into(),
  ValueShape::Option(_)|ValueShape::Result(_,_)=>format!("[{} x i8]",size(shape)?),
 })
}
/// Native-only aggregate of a Handler reply followed by all state
/// versions. No pointer or struct return crosses the external C ABI.
fn return_ty(f:&Function)->Result<String>{
 if !f.recoverable{
  return match &f.signature.result{
   Some(shape)=>ty(shape),None=>Ok("void".into()),
  };
 }
 let mut kinds=vec!["i1".to_string()];
 kinds.extend(f.signature.result.iter().chain(&f.captures)
  .map(ty).collect::<Result<Vec<_>>>()?);
 Ok(format!("{{ {} }}",kinds.join(", ")))
}
fn reg(r:Reg)->String{format!("%r{}",r.0)}
pub(super) struct Writer{
 pub(super) lines:Vec<String>,next:usize,current_label:String,
 tails:HashMap<usize,String>,pub(super) recoverable:bool,
}
impl Writer{
 pub(super) fn new()->Self{Self{
  lines:Vec::new(),next:0,current_label:String::new(),
  tails:HashMap::new(),recoverable:false,
 }}
 pub(super) fn line(&mut self,text:impl Into<String>){
  self.lines.push(format!("  {}",text.into()));
 }
 pub(super) fn label(&mut self,text:impl Into<String>){
  let text=text.into();self.current_label=text.clone();
  self.lines.push(format!("{text}:"));
 }
 fn temp(&mut self)->String{
  let id=self.next;self.next+=1;
  format!("%ntmp{id}")
 }
 fn check_false_traps(&mut self,condition:&str){
  let id=self.next;self.next+=1;
  if self.recoverable{
   self.line(format!(
    "br i1 {condition}, label %nestedok{id}, label %actor_failure"
   ));
  }else{
   self.line(format!(
    "br i1 {condition}, label %nestedok{id}, label %nestedtrap{id}"
   ));
   self.label(format!("nestedtrap{id}"));
   self.line("call void @llvm.trap()");
   self.line("unreachable");
  }
  self.label(format!("nestedok{id}"));
 }
 /// Cooperative Actor execution budget. Every entered MIR basic block
 /// consumes one fuel unit, including loop headers and short-circuit
 /// subexpressions. Exhaustion returns failure; it never traps or
 /// publishes state. Phi instructions must remain before this tick.
 fn budget_tick(&mut self){
  let current=self.temp();
  self.line(format!("{current} = load i64, ptr %fuel, align 8"));
  let positive=self.temp();
  self.line(format!("{positive} = icmp ne i64 {current}, 0"));
  self.check_false_traps(&positive);
  let next=self.temp();
  self.line(format!("{next} = sub i64 {current}, 1"));
  self.line(format!("store i64 {next}, ptr %fuel, align 8"));
 }
 fn tag(&mut self,shape:&ValueShape,source:Reg)->Result<String>{
  let aggregate=ty(shape)?;
  let tag=self.temp();
  self.line(format!("{tag} = extractvalue {aggregate} {}, 0",reg(source)));
  let valid=self.temp();
  self.line(format!("{valid} = icmp ule i8 {tag}, 1"));
  self.check_false_traps(&valid);
  Ok(tag)
 }
 fn make(&mut self,shape:&ValueShape,dest:Reg,variant:SumVariant,
  payload:Option<Reg>,kinds:&[ValueShape])->Result<()>{
  let slot=shape.variant_slot(variant).map_err(|e|CodegenError(e.0))?;
  let aggregate=ty(shape)?;
  let first=if payload.is_some(){self.temp()}else{reg(dest)};
  self.line(format!(
   "{first} = insertvalue {aggregate} zeroinitializer, i8 {}, 0",slot.tag
  ));
  let Some(child)=slot.payload else{return Ok(());};
  let payload=payload.ok_or_else(||CodegenError("missing native nested payload".into()))?;
  if kinds.get(payload.0)!=Some(child){
   return fail("native recursive constructor payload shape mismatch");
  }
  let offset=slot.payload_offset.ok_or_else(||
   CodegenError("native recursive constructor has no payload offset".into())
  )?;
  let bytes=size(child)?;
  let mut aggregate_value=first;
  for byte in 0..bytes{
   let encoded=match child{
    ValueShape::I64|ValueShape::U64=>{
     let part=if byte==0{reg(payload)}else{
      let shifted=self.temp();
      self.line(format!(
       "{shifted} = lshr i64 {}, {}",reg(payload),byte*8
      ));
      shifted
     };
     let narrow=self.temp();
     self.line(format!("{narrow} = trunc i64 {part} to i8"));
     narrow
    }
    ValueShape::Bool=>{
     let narrow=self.temp();
     self.line(format!("{narrow} = zext i1 {} to i8",reg(payload)));
     narrow
    }
    ValueShape::Option(_)|ValueShape::Result(_,_)=>{
     let narrow=self.temp();
     self.line(format!(
      "{narrow} = extractvalue {} {}, {byte}",
      ty(child)?,reg(payload)
     ));
     narrow
    }
   };
   let target=if byte+1==bytes{reg(dest)}else{self.temp()};
   self.line(format!(
    "{target} = insertvalue {aggregate} {aggregate_value}, i8 {encoded}, {}",
    offset+byte
   ));
   aggregate_value=target;
  }
  Ok(())
 }
 fn extract(&mut self,shape:&ValueShape,dest:Reg,source:Reg,
  variant:SumVariant,kinds:&[ValueShape])->Result<()>{
  let slot=shape.variant_slot(variant).map_err(|e|CodegenError(e.0))?;
  let child=slot.payload.ok_or_else(||
   CodegenError("cannot extract payload from None".into())
  )?;
  if kinds.get(dest.0)!=Some(child){
   return fail("nested extraction target has the wrong type");
  }
  let tag=self.tag(shape,source)?;
  let selected=self.temp();
  self.line(format!("{selected} = icmp eq i8 {tag}, {}",slot.tag));
  self.check_false_traps(&selected);
  let offset=slot.payload_offset.ok_or_else(||
   CodegenError("nested extraction has no offset".into())
  )?;
  let outer=ty(shape)?;
  match child{
   ValueShape::I64|ValueShape::U64=>{
    let mut combined="0".to_string();
    for byte in 0..8{
     let raw=self.temp();
     self.line(format!(
      "{raw} = extractvalue {outer} {}, {}",reg(source),offset+byte
     ));
     let wide=self.temp();
     self.line(format!("{wide} = zext i8 {raw} to i64"));
     let part=if byte==0{wide}else{
      let shifted=self.temp();
      self.line(format!("{shifted} = shl i64 {wide}, {}",byte*8));
      shifted
     };
     let output=if byte==7{reg(dest)}else{self.temp()};
     self.line(format!("{output} = or i64 {combined}, {part}"));
     combined=output;
    }
   }
   ValueShape::Bool=>{
    let raw=self.temp();
    self.line(format!(
     "{raw} = extractvalue {outer} {}, {offset}",reg(source)
    ));
    let valid=self.temp();
    self.line(format!("{valid} = icmp ule i8 {raw}, 1"));
    self.check_false_traps(&valid);
    self.line(format!("{} = icmp eq i8 {raw}, 1",reg(dest)));
   }
   ValueShape::Option(_)|ValueShape::Result(_,_)=>{
    let inner=ty(child)?;
    let length=size(child)?;
    let mut combined="zeroinitializer".to_string();
    for byte in 0..length{
     let part=self.temp();
     self.line(format!(
      "{part} = extractvalue {outer} {}, {}",reg(source),offset+byte
     ));
     let output=if byte+1==length{reg(dest)}else{self.temp()};
     self.line(format!(
      "{output} = insertvalue {inner} {combined}, i8 {part}, {byte}"
     ));
     combined=output;
    }
   }
  }
  Ok(())
 }
 /// Checked integer arithmetic produces exactly one SSA value and
 /// traps on signed/unsigned overflow, without exposing poison.
 fn checked_arithmetic(&mut self,operation:&str,dest:Reg,
  left:&str,right:&str){
  let pair=self.temp();
  self.line(format!(
   "{pair} = call {{ i64, i1 }} @llvm.{operation}.with.overflow.i64(i64 {left}, i64 {right})"
  ));
  self.line(format!(
   "{} = extractvalue {{ i64, i1 }} {pair}, 0",reg(dest)
  ));
  let overflow=self.temp();
  self.line(format!("{overflow} = extractvalue {{ i64, i1 }} {pair}, 1"));
  let safe=self.temp();
  self.line(format!("{safe} = xor i1 {overflow}, true"));
  self.check_false_traps(&safe);
 }
 fn integer_division(&mut self,dest:Reg,left:Reg,right:Reg,
  signed:bool,remainder:bool){
  let nonzero=self.temp();
  self.line(format!("{nonzero} = icmp ne i64 {}, 0",reg(right)));
  self.check_false_traps(&nonzero);
  if signed{
   let min=self.temp();
   self.line(format!(
    "{min} = icmp eq i64 {}, -9223372036854775808",reg(left)
   ));
   let minus_one=self.temp();
   self.line(format!(
    "{minus_one} = icmp eq i64 {}, -1",reg(right)
   ));
   let overflow=self.temp();
   self.line(format!("{overflow} = and i1 {min}, {minus_one}"));
   let safe=self.temp();
   self.line(format!("{safe} = xor i1 {overflow}, true"));
   self.check_false_traps(&safe);
  }
  let opcode=match (signed,remainder){
   (true,false)=>"sdiv",(false,false)=>"udiv",
   (true,true)=>"srem",(false,true)=>"urem",
  };
  self.line(format!(
   "{} = {opcode} i64 {}, {}",reg(dest),reg(left),reg(right)
  ));
 }
 pub(super) fn operation(&mut self,f:&Function,op:&Op,all:&HashMap<String,Signature>)
 ->Result<()>{
  let kind=|r:Reg|f.kinds.get(r.0).ok_or_else(||
   CodegenError("nested LLVM missing register type".into())
  );
  match op{
   Op::Const{dest,value}=>{
    match value{
     Value::I64(n)=>self.line(format!(
      "{} = add i64 0, {n}",reg(*dest)
     )),
     Value::U64(n)=>self.line(format!(
      "{} = add i64 0, {n}",reg(*dest)
     )),
     Value::Bool(n)=>self.line(format!(
      "{} = icmp eq i1 {}, true",reg(*dest),n
     )),
     _=>return fail("native nested Const expects scalar value"),
    }
   }
   Op::Make{dest,variant,payload}=>{
    self.make(kind(*dest)?,*dest,*variant,*payload,&f.kinds)?;
   }
   Op::Test{dest,source,variant}=>{
    let shape=kind(*source)?;
    let tag=self.tag(shape,*source)?;
    let tag_value=shape.variant_slot(*variant)
     .map_err(|e|CodegenError(e.0))?.tag;
    self.line(format!(
     "{} = icmp eq i8 {tag}, {tag_value}",reg(*dest)
    ));
   }
   Op::Extract{dest,source,variant}=>{
    self.extract(kind(*source)?,*dest,*source,*variant,&f.kinds)?;
   }
   Op::Equal{dest,left,right}=>{
    let lhs=ty(kind(*left)?)?;
    self.line(format!(
     "{} = icmp eq {lhs} {}, {}",reg(*dest),reg(*left),reg(*right)
    ));
   }
   Op::Binary{dest,op,left,right}=>{
    let source=kind(*left)?;
    let signed=source==&ValueShape::I64;
    let prefix=if signed{"s"}else{"u"};
    match op{
     Binary::Add|Binary::Subtract|Binary::Multiply=>{
      let operation=match op{
       Binary::Add=>"add",Binary::Subtract=>"sub",
       Binary::Multiply=>"mul",_=>unreachable!()
      };
      self.checked_arithmetic(&format!("{prefix}{operation}"),
       *dest,&reg(*left),&reg(*right));
     }
     Binary::Divide|Binary::Remainder=>{
      self.integer_division(*dest,*left,*right,signed,
       *op==Binary::Remainder);
     }
     Binary::Less|Binary::LessEqual|Binary::Greater|Binary::GreaterEqual=>{
      let compare=match op{
       Binary::Less=>"lt",Binary::LessEqual=>"le",
       Binary::Greater=>"gt",Binary::GreaterEqual=>"ge",
       _=>unreachable!()
      };
      self.line(format!(
       "{} = icmp {prefix}{compare} i64 {}, {}",
       reg(*dest),reg(*left),reg(*right)
      ));
     }
     Binary::NotEqual=>{
      self.line(format!(
       "{} = icmp ne {} {}, {}",reg(*dest),ty(source)?,
       reg(*left),reg(*right)
      ));
     }
    }
   }
   Op::Unary{dest,op,value}=>match op{
    Unary::Neg=>self.checked_arithmetic(
     "ssub",*dest,"0",&reg(*value)
    ),
    Unary::Not=>self.line(format!(
     "{} = xor i1 {}, true",reg(*dest),reg(*value)
    )),
   },
   Op::Call{name,args,..}|Op::CallUnit{name,args}=>{
    let sig=all.get(name).ok_or_else(||
     CodegenError("missing native recursive call signature".into())
    )?;
    let args=args.iter().zip(&sig.parameters).map(|(arg,kind)|
     Ok(format!("{} {}",ty(kind)?,reg(*arg)))
    ).collect::<Result<Vec<_>>>()?.join(", ");
    let name=symbol(name)?;
    if let Op::Call{dest,..}=op{
     let output=ty(kind(*dest)?)?;
     self.line(format!("{} = call {output} @{name}({args})",reg(*dest)));
    }else{self.line(format!("call void @{name}({args})"));}
   }
   Op::Phi{dest,sources}=>{
    let incoming=sources.iter().map(|(pred,r)|format!(
     "[ {}, %__nested_tail_{}__ ]",reg(*r),pred.0
    )).collect::<Vec<_>>().join(", ");
    self.line(format!(
     "{} = phi {} {incoming}",reg(*dest),ty(kind(*dest)?)?
    ));
   }
  }
  Ok(())
 }
 fn function(&mut self,f:&Function,all:&HashMap<String,Signature>)
 ->Result<String>{
  self.lines.clear();self.next=0;self.tails.clear();
  self.recoverable=f.recoverable;
  let name=symbol(&f.name)?;
  let output=return_ty(f)?;
  let mut args=f.signature.parameters.iter().zip(&f.parameters)
   .map(|(k,r)|Ok(format!("{} {}",ty(k)?,reg(*r))))
   .collect::<Result<Vec<_>>>()?;
  if f.recoverable{args.push("ptr %fuel".into());}
  self.lines.push(format!("define {output} @{name}({}) {{",args.join(", ")));
  for (i,block) in f.blocks.iter().enumerate(){
   self.label(format!("bb{i}"));
   for op in block.operations.iter().take_while(|op|matches!(op,Op::Phi{..})){
    self.operation(f,op,all)?;
   }
   if f.recoverable{self.budget_tick();}
   for op in block.operations.iter().skip_while(|op|matches!(op,Op::Phi{..})){
    self.operation(f,op,all)?;
    if self.lines.len()>MAX_NATIVE_IR_LINES{
     return fail("native recursive LLVM instruction expansion budget exceeded");
    }
   }
   self.tails.insert(i,self.current_label.clone());
   match block.exit.as_ref().ok_or_else(||
    CodegenError("nested LLVM block has no terminator".into())
   )?{
    Exit::Return(r)=>self.line(format!(
     "ret {} {}",ty(&f.kinds[r.0])?,reg(*r)
    )),
    Exit::ReturnUnit=>self.line("ret void"),
    Exit::ReturnCaptured{reply,values}=>{
     let result_ty=return_ty(f)?;
     let status=self.temp();
     self.line(format!(
      "{status} = insertvalue {result_ty} zeroinitializer, i1 true, 0"
     ));
     let mut assembled=status;
     let mut at=1usize;
     for value in reply.iter().chain(values.iter()){
      let kind=f.kinds.get(value.0)
       .ok_or_else(||CodegenError("Actor native return has invalid register".into()))?;
      let target=self.temp();
      self.line(format!(
       "{target} = insertvalue {result_ty} {assembled}, {} {}, {at}",
       ty(kind)?,reg(*value)
      ));
      assembled=target;
      at+=1;
     }
     self.line(format!("ret {result_ty} {assembled}"));
    }
    Exit::Jump(b)=>self.line(format!("br label %bb{}",b.0)),
    Exit::Branch{condition,yes,no}=>self.line(format!(
     "br i1 {}, label %bb{}, label %bb{}",reg(*condition),yes.0,no.0
    )),
    Exit::Trap=>{
     if f.recoverable{
      self.line("br label %actor_failure");
     }else{
      self.line("call void @llvm.trap()");
      self.line("unreachable");
     }
    }
   }
  }
  if f.recoverable{
   self.label("actor_failure");
   self.line(format!("ret {output} zeroinitializer"));
  }
  self.lines.push("}".into());
  let mut content=self.lines.join("\n");
  for (block,tail) in &self.tails{
   content=content.replace(&format!("__nested_tail_{block}__"),tail);
  }
  if content.contains("__nested_tail_"){
   return fail("unresolved native nested phi predecessor label");
  }
  Ok(content)
 }
}
/// Emit a native library module without the executable main() shim.
/// This entrypoint is for same-CodeImage callers such as typed Actor
/// bridges. The recursive array calling convention remains private.
pub fn emit_library_ir(program:&Program)->Result<String>{
 emit_library_ir_captured(program,&HashMap::new())
}
/// Emit a private multi-output Actor module. Each captured state field
/// is a distinct SSA value in the return aggregate; the C bridge writes
/// the fields only to scratch buffers, never to committed Host state.
pub fn emit_library_ir_captured(
 program:&Program,captures:&HashMap<String,Vec<String>>
)->Result<String>{
 let functions=nested::lower_with_captures(program,captures)
  .map_err(|e|CodegenError(e.0))?;
 // The native Actor ABI has an implicit per-invocation fuel pointer.
 // Calls crossing this boundary without forwarding that pointer would
 // produce incorrect LLVM signatures and evade execution accounting.
 // Until fuel-aware private helper calls are implemented, reject them.
 let fallible=functions.iter().filter(|f|f.recoverable)
  .map(|f|f.name.as_str()).collect::<std::collections::HashSet<_>>();
 for f in &functions{
  for op in f.blocks.iter().flat_map(|block|&block.operations){
   match op{
    Op::Call{name,..}|Op::CallUnit{name,..}
      if f.recoverable||fallible.contains(name.as_str())=>
       return fail("native Actor calls require explicit fuel-aware helper ABI"),
    _=>{}
   }
  }
 }
 let mut all=HashMap::new();
 for f in &functions{
  symbol(&f.name)?;
  for k in f.kinds.iter().chain(f.signature.parameters.iter())
   .chain(f.signature.result.iter()){
   size(k)?;
  }
  all.insert(f.name.clone(),f.signature.clone());
 }
 let mut out=vec![
  "; ucell recursive tagged value AOT, private intra-image byte-array ABI".into(),
  "declare void @llvm.trap()".into(),
  "declare { i64, i1 } @llvm.sadd.with.overflow.i64(i64,i64)".into(),
  "declare { i64, i1 } @llvm.uadd.with.overflow.i64(i64,i64)".into(),
  "declare { i64, i1 } @llvm.ssub.with.overflow.i64(i64,i64)".into(),
  "declare { i64, i1 } @llvm.usub.with.overflow.i64(i64,i64)".into(),
  "declare { i64, i1 } @llvm.smul.with.overflow.i64(i64,i64)".into(),
  "declare { i64, i1 } @llvm.umul.with.overflow.i64(i64,i64)".into(),
 ];
 for f in &functions{
  out.push(Writer::new().function(f,&all)?);
 }
 Ok(out.join("\n")+"\n")
}
pub fn emit_ir(program:&Program)->Result<String>{
 let mut output=emit_library_ir(program)?;
 let functions=nested::lower(program).map_err(|e|CodegenError(e.0))?;
 let main=functions.iter().find(|f|f.name=="main").ok_or_else(||
  CodegenError("nested program has no main".into())
 )?;
 if !main.parameters.is_empty(){
  return fail("nested main must not accept parameters");
 }
 let mut out=vec!["define i32 @main() {".into()];
 out.push("entry:".into());
 match &main.signature.result{
  None=>{
   out.push("  call void @ucell_main()".into());
   out.push("  ret i32 0".into());
  }
  Some(ValueShape::Bool)=>{
   out.push("  %exit = call i1 @ucell_main()".into());
   out.push("  %status = zext i1 %exit to i32".into());
   out.push("  ret i32 %status".into());
  }
  Some(ValueShape::I64|ValueShape::U64)=>{
   out.push("  %exit = call i64 @ucell_main()".into());
   out.push("  %status = trunc i64 %exit to i32".into());
   out.push("  ret i32 %status".into());
  }
  Some(shape @ (ValueShape::Option(_)|ValueShape::Result(_,_)))=>{
   let result=ty(shape)?;
   out.push(format!("  %exit = call {result} @ucell_main()"));
   out.push(format!("  %exittag = extractvalue {result} %exit, 0"));
   out.push("  %valid = icmp ule i8 %exittag, 1".into());
   out.push("  br i1 %valid, label %exit_ok, label %exit_bad".into());
   out.push("exit_bad:".into());
   out.push("  call void @llvm.trap()".into());
   out.push("  unreachable".into());
   out.push("exit_ok:".into());
   let ok=if matches!(shape,ValueShape::Option(_)){1}else{0};
   out.push(format!("  %success = icmp eq i8 %exittag, {ok}"));
   out.push("  %status = select i1 %success, i32 0, i32 1".into());
   out.push("  ret i32 %status".into());
  }
 }
 out.push("}".into());
 output.push_str(&out.join("\n"));
 output.push('\n');
 Ok(output)
}

#[cfg(test)]
mod tests{
 use super::*;
 use ucellc_parser::parse;
 #[test]
 fn nested_sum_native_ir_exposes_typed_calls_tag_checks_and_payload_extraction(){
  let source=r#"
   fn inspect(value:Option<Result<u64,bool>>)->u64{
    match value{
     Some(inner)=>{
      match inner{
       Ok(number)=>{return number;},
       Err(reason)=>{return 0;}
      }
     },
     None=>{return 0;}
    }
   }
   fn main()->Option<Result<u64,bool>>{
    let value:Option<Result<u64,bool>>=Some(Ok(18446744073709551615));
    let n:u64=inspect(value);
    return Some(Ok(n));
   }
  "#;
  let ir=emit_ir(&parse(source).unwrap()).unwrap();
  assert!(ir.contains("define i64 @ucell_inspect([24 x i8] %r0)"),"{ir}");
  assert!(ir.contains("define [24 x i8] @ucell_main()"),"{ir}");
  assert!(ir.contains("call i64 @ucell_inspect([24 x i8]"),"{ir}");
  assert!(ir.contains("extractvalue [24 x i8]"),"{ir}");
  assert!(ir.contains("extractvalue [16 x i8]"),"{ir}");
  assert!(ir.contains("icmp ule i8"),"{ir}");
  assert!(ir.contains("call void @llvm.trap()"),"{ir}");
  assert!(ir.contains("insertvalue [24 x i8]"),"{ir}");
  assert!(ir.contains("insertvalue [16 x i8]"),"{ir}");
  assert!(ir.contains("18446744073709551615"),"{ir}");
 }
 #[test]
 fn recursive_native_phi_preserves_nested_sum_type_and_predecessor_labels(){
  let source=r#"
   fn select(flag:bool)->Option<Result<u64,bool>>{
    let result:Option<Result<u64,bool>>=None();
    if flag{result=Some(Ok(7));}
    else{result=Some(Err(true));}
    return result;
   }
   fn main()->Option<Result<u64,bool>>{return select(true);}
  "#;
  let ir=emit_ir(&parse(source).unwrap()).unwrap();
  assert!(ir.contains("phi [24 x i8]"),"{ir}");
  assert!(ir.contains("call [24 x i8] @ucell_select(i1"),"{ir}");
  assert!(!ir.contains("__nested_tail_"),"{ir}");
  assert!(ir.contains("ret [24 x i8]"),"{ir}");
 }
 #[test]
 fn nested_sum_return_and_unit_main_share_private_native_module(){
  let source=r#"
   fn value()->Result<Option<u64>,bool>{return Ok(Some(7));}
   fn touch(n:Result<Option<u64>,bool>){return;}
   fn main(){touch(value());}
  "#;
  let ir=emit_ir(&parse(source).unwrap()).unwrap();
  assert!(ir.contains("define [24 x i8] @ucell_value()"),"{ir}");
  assert!(ir.contains("define void @ucell_touch([24 x i8]"),"{ir}");
  assert!(ir.contains("call void @ucell_touch([24 x i8]"),"{ir}");
  assert!(ir.contains("define i32 @main()"),"{ir}");
  assert!(ir.contains("call void @ucell_main()"),"{ir}");
 }
 #[test]
 fn private_actor_native_abi_returns_reply_and_state_atomically(){
  let program=parse(
   "fn save(value:Option<Result<u64,bool>>,enabled:bool,     next:Option<Result<u64,bool>>)->Option<Result<u64,bool>>{     value=next; if enabled{return value;}     else{return Some(Err(true));}}"
  ).unwrap();
  let capture=HashMap::from([(
   "save".to_owned(),vec!["value".to_owned(),"enabled".to_owned()]
  )]);
  let ir=emit_library_ir_captured(&program,&capture).unwrap();
  assert!(ir.contains(
   "define { i1, [24 x i8], [24 x i8], i1 } @ucell_save("
  ),"{ir}");
  assert!(ir.contains(
   "insertvalue { i1, [24 x i8], [24 x i8], i1 } zeroinitializer, i1 true, 0"
  ),"{ir}");
  assert!(ir.contains("ret { i1, [24 x i8], [24 x i8], i1 }"),"{ir}");
  assert!(ir.contains("ptr %fuel"),"{ir}");
  assert!(ir.contains("actor_failure:"),"{ir}");
  assert!(ir.contains("ret { i1, [24 x i8], [24 x i8], i1 } zeroinitializer"),"{ir}");
  assert!(!ir.contains("call void @llvm.trap()"),"{ir}");
  assert!(!ir.contains("define i32 @main()"),"{ir}");
  let plain=emit_library_ir(&program).unwrap();
  assert!(plain.contains("define [24 x i8] @ucell_save("),"{plain}");
 }
 #[test]
 fn recoverable_native_math_failure_returns_status_instead_of_trapping(){
  let ast=parse(
   "fn calculate(n:u64,scale:u64)->Option<Result<u64,bool>>{ \
    let value:u64=n*scale; let result:u64=value/scale; \
    return Some(Ok(result)); }"
  ).unwrap();
  let captured=HashMap::from([(
   "calculate".to_owned(),vec!["n".to_owned()]
  )]);
  let ir=emit_library_ir_captured(&ast,&captured).unwrap();
  assert!(ir.contains("@llvm.umul.with.overflow.i64"),"{ir}");
  assert!(ir.contains("udiv i64"),"{ir}");
  assert!(ir.contains("icmp ne i64"),"{ir}");
  assert!(ir.contains("label %actor_failure"),"{ir}");
  assert!(!ir.contains("call void @llvm.trap()"),"{ir}");
  assert!(ir.contains("ret { i1, [24 x i8], i64 } zeroinitializer"),"{ir}");
 }
 #[test]
 fn actor_budget_check_follows_phi_and_runs_at_every_cfg_block_entry(){
  let ast=parse(
   "fn loop(n:u64)->Option<u64>{let step:u64=0; \
    while step<n{step+=1;if step==5{break;}}return Some(step);}"
  ).unwrap();
  let captured=HashMap::from([(
   "loop".to_owned(),vec!["n".to_owned()]
  )]);
  let ir=emit_library_ir_captured(&ast,&captured).unwrap();
  assert!(ir.contains("ptr %fuel"),"{ir}");
  assert!(ir.contains("load i64, ptr %fuel, align 8"),"{ir}");
  assert!(ir.contains("store i64"),"{ir}");
  assert!(ir.contains("ptr %fuel, align 8"),"{ir}");
  assert!(ir.contains("phi i64"),"{ir}");
  let lines=ir.lines().collect::<Vec<_>>();
  let mut blocks=0;
  for (index,line) in lines.iter().enumerate(){
   if !line.starts_with("bb")||!line.ends_with(':'){continue;}
   blocks+=1;
   let entry=&lines[index+1..];
   let phis=entry.iter().take_while(|line|line.contains(" = phi ")).count();
   assert!(entry[phis].contains(" = load i64, ptr %fuel, align 8"),
    "every block must tick immediately after its Phi nodes: {line}\n{ir}");
  }
  assert!(blocks>=4,"expected loop and break CFG blocks: {ir}");
  assert!(!ir.contains("call void @llvm.trap()"),"{ir}");
 }
 #[test]
 fn native_actor_rejects_unaccounted_calls_across_fuel_abi(){
  let ast=parse(
   "fn helper(v:u64)->u64{return v;} \
    fn main(v:u64)->u64{return helper(v);}"
  ).unwrap();
  let only_main=HashMap::from([("main".into(),vec!["v".into()])]);
  assert!(emit_library_ir_captured(&ast,&only_main).is_err());
  let only_helper=HashMap::from([("helper".into(),vec!["v".into()])]);
  assert!(emit_library_ir_captured(&ast,&only_helper).is_err());
  assert!(emit_library_ir(&ast).is_ok());
 }
 #[test]
 fn actor_profile_without_state_fields_still_returns_recoverable_status(){
  let ast=parse("fn echo(v:bool)->bool{return v;}").unwrap();
  let captured=HashMap::from([("echo".into(),vec![])]);
  let ir=emit_library_ir_captured(&ast,&captured).unwrap();
  assert!(ir.contains("define { i1, i1 } @ucell_echo(i1 %r0, ptr %fuel)"),"{ir}");
  assert!(ir.contains("ret { i1, i1 } zeroinitializer"),"{ir}");
 }
 #[test]
 fn recursive_library_profile_emits_callable_functions_without_main_shim(){
  let ir=emit_library_ir(&parse(
   "fn echo(value:Option<Result<u64,bool>>)->Option<Result<u64,bool>>{return value;}"
  ).unwrap()).unwrap();
  assert!(ir.contains("define [24 x i8] @ucell_echo([24 x i8] %r0)"));
  assert!(!ir.contains("define i32 @main()"));
  assert!(ir.contains("declare void @llvm.trap()"));
 }
 #[test]
 fn native_numeric_profile_emits_signed_unsigned_overflow_and_division_guards(){
  let src=r#"
   fn signed(a:i64,b:i64)->Option<Result<i64,bool>>{
    let n:i64=a+b*2;
    if n>=0{return Some(Ok(n/b));}
    else{return Some(Err(true));}
   }
   fn unsigned(a:u64,b:u64)->Option<Result<u64,bool>>{
    let n:u64=a*b;
    if n<b{return Some(Err(false));}
    else{return Some(Ok(n%b));}
   }
   fn main()->Option<Result<u64,bool>>{return unsigned(9,2);}
  "#;
  let ir=emit_ir(&parse(src).unwrap()).unwrap();
  assert!(ir.contains("@llvm.sadd.with.overflow.i64"),"{ir}");
  assert!(ir.contains("@llvm.smul.with.overflow.i64"),"{ir}");
  assert!(ir.contains("@llvm.umul.with.overflow.i64"),"{ir}");
  assert!(ir.contains("sdiv i64"),"{ir}");
  assert!(ir.contains("urem i64"),"{ir}");
  assert!(ir.contains("icmp ne i64"),"{ir}");
  assert!(ir.contains("icmp sge i64"),"{ir}");
  assert!(ir.contains("icmp ult i64"),"{ir}");
  assert!(ir.contains("icmp eq i64"),"{ir}");
  assert!(ir.contains("call void @llvm.trap()"),"{ir}");
 }
 #[test]
 fn native_nested_while_produces_header_and_exit_phi_and_dynamic_byte_payload(){
  let src=r#"
   fn accumulate(limit:u64)->Option<Result<u64,bool>>{
    let n:u64=0;
    let result:Option<Result<u64,bool>>=None();
    while n<limit{
     n+=1;
     if n==3{continue;}
     result=Some(Ok(n));
     if n==6{break;}
    }
    return result;
   }
   fn main()->Option<Result<u64,bool>>{return accumulate(8);}
  "#;
  let ir=emit_ir(&parse(src).unwrap()).unwrap();
  assert!(ir.contains("phi i64"),"{ir}");
  assert!(ir.contains("phi [24 x i8]"),"{ir}");
  assert!(ir.contains("icmp ult i64"),"{ir}");
  assert!(ir.contains("@llvm.uadd.with.overflow.i64"),"{ir}");
  assert!(ir.contains("insertvalue [24 x i8]"),"{ir}");
  assert!(ir.contains("br label %bb"),"{ir}");
  assert!(!ir.contains("__nested_tail_"),"{ir}");
 }
 #[test]
 fn boolean_short_circuit_uses_branch_and_phi_instead_of_eager_and(){
  let src=r#"
   fn both(a:bool,b:bool)->Option<Result<u64,bool>>{
    if a&&b{return Some(Ok(7));}
    else{return Some(Err(false));}
   }
   fn main()->Option<Result<u64,bool>>{return both(true,false);}
  "#;
  let ir=emit_ir(&parse(src).unwrap()).unwrap();
  assert!(ir.contains("phi i1"),"{ir}");
  assert!(ir.contains("br i1"),"{ir}");
  assert!(!ir.contains("and i1 %r0, %r1"),"{ir}");
 }
 #[test]
 fn native_phi_uses_actual_predecessor_tail_after_tag_safety_split(){
  use ucellc_mir::nested::{BasicBlock,Block,Reg};
  let sum=ValueShape::Option(Box::new(ValueShape::Result(
   Box::new(ValueShape::U64),Box::new(ValueShape::Bool)
  )));
  let signature=Signature{
   parameters:vec![sum.clone(),ValueShape::Bool],
   result:Some(ValueShape::U64),
  };
  let f=Function{
   name:"phi_tail".into(),signature:signature.clone(),
   captures:Vec::new(),recoverable:false,
   parameters:vec![Reg(0),Reg(1)],
   kinds:vec![sum,ValueShape::Bool,ValueShape::Bool,
     ValueShape::U64,ValueShape::U64,ValueShape::U64,ValueShape::Bool],
   blocks:vec![
    BasicBlock{operations:vec![Op::Test{
     dest:Reg(2),source:Reg(0),variant:SumVariant::Some,
    }],exit:Some(Exit::Branch{condition:Reg(1),yes:Block(1),no:Block(2)})},
    BasicBlock{operations:vec![
     Op::Test{dest:Reg(6),source:Reg(0),variant:SumVariant::Some},
     Op::Const{dest:Reg(3),value:Value::U64(11)},
    ],exit:Some(Exit::Jump(Block(3)))},
    BasicBlock{operations:vec![
     Op::Const{dest:Reg(4),value:Value::U64(22)},
    ],exit:Some(Exit::Jump(Block(3)))},
    BasicBlock{operations:vec![
     Op::Phi{dest:Reg(5),sources:vec![
      (Block(1),Reg(3)),(Block(2),Reg(4))
     ]},
    ],exit:Some(Exit::Return(Reg(5)))},
   ]
  };
  let mut all=HashMap::new();
  all.insert("phi_tail".into(),signature);
  nested::verify(&f,&all).unwrap();
  let ir=Writer::new().function(&f,&all).unwrap();
  assert!(ir.contains("phi i64 [ %r3, %nestedok"),"{ir}");
  assert!(ir.contains("[ %r4, %bb2 ]"),"{ir}");
  assert!(!ir.contains("__nested_tail_"),"{ir}");
 }
 #[test]
 fn same_size_but_different_sum_shapes_cannot_cross_typed_calls(){
  let source=
   "fn accept(x:Option<u64>)->Option<u64>{return x;} \
    fn main()->Option<Result<u64,bool>>{ \
     let mismatched:Result<u64,bool>=Ok(7); \
     let result:Option<u64>=accept(mismatched);return None();}";
  let parsed=parse(source).unwrap();
  let result=emit_ir(&parsed);
  assert!(result.is_err(),"semantic type equality must survive array ABI erasure");
 }
 #[test]
 fn native_codegen_rejects_nonexhaustive_nested_match_and_wrong_payloads(){
  for source in [
   "fn main()->Option<Result<u64,bool>>{return Some(Ok(false));}",
   "fn main()->Option<Result<u64,bool>>{return Some(Some(7));}",
   "fn f(v:Option<Result<u64,bool>>)->u64{match v{Some(x)=>{return 7;}}} fn main()->u64{return 1;}",
  ]{
   assert!(emit_ir(&parse(source).unwrap()).is_err(),"{source}");
  }
 }
}

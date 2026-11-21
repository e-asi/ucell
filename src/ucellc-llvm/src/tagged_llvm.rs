//! Executable LLVM aggregate AOT for the narrow synchronous tagged
//! Option/Result MIR. ABI remains experimental and private to one
//! linked source image: no C ABI, async frame or cross-image ABI.
use std::collections::HashMap;
use ucellc_mir::tagged::{
  self,Block,Exit,FunctionMir,Kind,Op,Reg,
  Scalar,Signature,Sum
};
use ucellc_parser::{Program,Type,Expr};
use ucellc_mir::sum_layout::{constant_expr,ValueShape};
use super::{symbol,CodegenError,Result,fail};
fn scalar(t:Scalar)->&'static str{
 match t{Scalar::Bool=>"i1",Scalar::I64|Scalar::U64=>"i64"}
}
fn kind_ty(kind:Kind)->&'static str{
 match kind{Kind::Scalar(t)=>scalar(t),Kind::Sum(s)=>llvm(s),Kind::Unit=>"void"}
}
fn wide(sum:Sum)->bool{
 !matches!(sum,Sum::Option(Scalar::Bool)|Sum::Result(Scalar::Bool,Scalar::Bool))
}
fn llvm(sum:Sum)->&'static str{
 if wide(sum){"{ i8, i64 }"}else{"{ i8, i1 }"}
}
fn storage(sum:Sum)->&'static str{
 if wide(sum){"i64"}else{"i1"}
}
/// Confirm that the existing shallow register ABI and the recursive
/// inline layout planner agree before emitting aggregate native code.
/// Nested payloads still require their own LLVM lowering and cannot
/// enter the shallow tagged register ABI through this check.
fn validate_sum_layout(sum:Sum)->Result<()>{
 let layout=sum.value_shape().layout().map_err(|e|
  CodegenError(format!("native sum layout: {}",e.0))
 )?;
 let (size,align,offset)=if wide(sum){(16,8,8)}else{(2,1,1)};
 if layout.size!=size||layout.align!=align||
    layout.tag_offset!=Some(0)||layout.payload_offset!=Some(offset){
  return fail("tagged LLVM aggregate ABI disagrees with value layout");
 }
 Ok(())
}
fn reg(reg:Reg)->String{format!("%r{}",reg.0)}
struct Writer{
 lines:Vec<String>,next:usize,
 current_label:String,
 // LLVM safety checks split a MIR basic block into tagok*/tagtrap*
 // blocks. Phi sources must refer to the ACTUAL LLVM predecessor label
 // from which the jump was emitted, never blindly to bbN.
 block_tails:HashMap<usize,String>,
}
impl Writer{
 fn new()->Self{Self{
  lines:Vec::new(),next:0,current_label:String::new(),
  block_tails:HashMap::new(),
 }}
 fn line(&mut self,line:impl Into<String>){
  self.lines.push(format!("  {}",line.into()));
 }
 fn label(&mut self,name:impl Into<String>){
  let name=name.into();
  self.current_label=name.clone();
  self.lines.push(format!("{name}:"));
 }
 fn temp(&mut self)->String{
  let id=self.next;self.next+=1;
  format!("%sumtmp{id}")
 }
 fn check_or_trap(&mut self,error:&str){
  let id=self.next;self.next+=1;
  self.line(format!("br i1 {error}, label %tagtrap{id}, label %tagok{id}"));
  self.label(format!("tagtrap{id}"));
  self.line("call void @llvm.trap()");
  self.line("unreachable");
  self.label(format!("tagok{id}"));
 }
 fn checked_arithmetic(&mut self,
  opcode:&str,dest:Reg,left:&str,right:&str
 ){
  let pair=self.temp();
  self.line(format!(
   "{pair} = call {{ i64, i1 }} @llvm.{opcode}.with.overflow.i64(i64 {left}, i64 {right})"
  ));
  self.line(format!("{} = extractvalue {{ i64, i1 }} {pair}, 0",reg(dest)));
  let overflow=self.temp();
  self.line(format!("{overflow} = extractvalue {{ i64, i1 }} {pair}, 1"));
  self.check_or_trap(&overflow);
 }
 fn tag_raw(&mut self,source:Reg,sum:Sum)->String{
  let tag=self.temp();
  self.line(format!("{tag} = extractvalue {} {}, 0",llvm(sum),reg(source)));
  tag
 }
 fn tag(&mut self,source:Reg,sum:Sum)->String{
  let tag=self.tag_raw(source,sum);
  // Validate untrusted native ABI boundaries. All subsequent native
  // aggregate values are either checked parameters, compiler-built
  // variants, or calls to other verified functions in this image.
  let invalid=self.temp();
  self.line(format!("{invalid} = icmp ugt i8 {tag}, 1"));
  self.check_or_trap(&invalid);
  tag
 }
 fn operation(&mut self,function:&FunctionMir,op:&Op,
  all:&HashMap<String,Signature>
 )->Result<()>{
  let kind=|r:Reg|function.kinds.get(r.0).copied().ok_or_else(||
   CodegenError("invalid tagged LLVM register".into())
  );
  match op{
   Op::Phi{dest,sources}=>{
    let ty=kind_ty(kind(*dest)?);
    let incoming=sources.iter().map(|(block,source)|{
     let predecessor=self.block_tails.get(&block.0).ok_or_else(||
      CodegenError("Phi refers to a missing LLVM predecessor tail".into())
     )?;
     Ok(format!("[ {}, %{} ]",reg(*source),predecessor))
    }).collect::<Result<Vec<_>>>()?.join(", ");
    self.line(format!("{} = phi {ty} {incoming}",reg(*dest)));
   }
   Op::ConstI64{dest,value}=>self.line(format!(
    "{} = add i64 0, {value}",reg(*dest)
   )),
   Op::ConstU64{dest,value}=>self.line(format!(
    "{} = add i64 0, {value}",reg(*dest)
   )),
   Op::ConstBool{dest,value}=>self.line(format!(
    "{} = icmp eq i1 {}, true",reg(*dest),
    if *value{"true"}else{"false"}
   )),
   Op::Add{dest,left,right}|Op::Subtract{dest,left,right}|
   Op::Multiply{dest,left,right}=>{
    let Kind::Scalar(kind)=kind(*dest)? else{
     return fail("tagged arithmetic destination not scalar");
    };
    let prefix=if kind==Scalar::U64{"u"}else{"s"};
    let operation=match op{
     Op::Add{..}=>"add",
     Op::Subtract{..}=>"sub",
     Op::Multiply{..}=>"mul",
     _=>unreachable!()
    };
    self.checked_arithmetic(&format!("{prefix}{operation}"),
     *dest,&reg(*left),&reg(*right));
   }
   Op::Divide{dest,left,right}|Op::Remainder{dest,left,right}=>{
    let Kind::Scalar(source_ty)=kind(*dest)? else{
     return fail("integer division destination not scalar");
    };
    // LLVM sdiv/srem/udiv/urem are poison for division by zero,
    // and signed min/-1 overflows. Always guard before emitting
    // the native operation, rather than trusting a runtime trap.
    let zero=self.temp();
    self.line(format!("{zero} = icmp eq i64 {}, 0",reg(*right)));
    self.check_or_trap(&zero);
    if source_ty==Scalar::I64{
     let minimum=self.temp();
     self.line(format!(
      "{minimum} = icmp eq i64 {}, -9223372036854775808",reg(*left)
     ));
     let negative_one=self.temp();
     self.line(format!(
      "{negative_one} = icmp eq i64 {}, -1",reg(*right)
     ));
     let overflow=self.temp();
     self.line(format!(
      "{overflow} = and i1 {minimum}, {negative_one}"
     ));
     self.check_or_trap(&overflow);
    }
    let op=match (matches!(op,Op::Remainder{..}),source_ty){
     (false,Scalar::I64)=>"sdiv",
     (false,Scalar::U64)=>"udiv",
     (true,Scalar::I64)=>"srem",
     (true,Scalar::U64)=>"urem",
     _=>return fail("integer division requires i64/u64"),
    };
    self.line(format!(
     "{} = {op} i64 {}, {}",reg(*dest),reg(*left),reg(*right)
    ));
   }
   Op::Less{dest,left,right}|Op::LessEqual{dest,left,right}|
   Op::Greater{dest,left,right}|Op::GreaterEqual{dest,left,right}=>{
    let Kind::Scalar(source_ty)=kind(*left)? else{
     return fail("integer ordering source not scalar");
    };
    let prefix=match source_ty{
     Scalar::I64=>"s",Scalar::U64=>"u",
     Scalar::Bool=>return fail("boolean ordering is unsupported"),
    };
    let order=match op{
     Op::Less{..}=>"lt",
     Op::LessEqual{..}=>"le",
     Op::Greater{..}=>"gt",
     Op::GreaterEqual{..}=>"ge",
     _=>unreachable!(),
    };
    self.line(format!(
     "{} = icmp {prefix}{order} i64 {}, {}",
     reg(*dest),reg(*left),reg(*right)
    ));
   }
   Op::Equal{dest,left,right}|Op::NotEqual{dest,left,right}=>{
    let Kind::Scalar(source_ty)=kind(*left)? else{
     return fail("tagged comparison source not scalar");
    };
    let comparison=if matches!(op,Op::Equal{..}){"eq"}else{"ne"};
    self.line(format!("{} = icmp {comparison} {} {}, {}",
     reg(*dest),scalar(source_ty),reg(*left),reg(*right)
    ));
   }
   Op::Neg{dest,value}=>{
    self.checked_arithmetic("ssub",*dest,"0",&reg(*value));
   }
   Op::Not{dest,value}=>self.line(format!(
    "{} = xor i1 {}, true",reg(*dest),reg(*value)
   )),
   Op::CallUnit{name,args}=>{
    let sig=all.get(name).ok_or_else(||
     CodegenError("unknown void callee".into())
    )?;
    if sig.result!=Kind::Unit{return fail("void call requires a void callee");}
    let values=args.iter().zip(&sig.parameters)
     .map(|(arg,kind)|format!("{} {}",kind_ty(*kind),reg(*arg)))
     .collect::<Vec<_>>().join(", ");
    self.line(format!("call void @{}({values})",symbol(name)?));
   }
   Op::Call{dest,name,args}=>{
    let sig=all.get(name).ok_or_else(||
     CodegenError("unknown tagged callee".into())
    )?;
    let values=args.iter().zip(&sig.parameters)
     .map(|(arg,kind)|format!("{} {}",kind_ty(*kind),reg(*arg)))
     .collect::<Vec<_>>().join(", ");
    self.line(format!("{} = call {} @{}({values})",
     reg(*dest),kind_ty(sig.result),symbol(name)?));
   }
   Op::Make{dest,sum,variant,payload}=>{
    let tag=variant.tag(*sum).ok_or_else(||
     CodegenError("invalid tagged sum variant".into())
    )?;
    let head=self.temp();
    self.line(format!(
     "{head} = insertvalue {} undef, i8 {tag}, 0",llvm(*sum)
    ));
    let stored=if let Some(source)=payload{
     let Kind::Scalar(actual)=kind(*source)? else{
      return fail("tagged payload is not a scalar");
     };
     if actual==Scalar::Bool && wide(*sum){
      let promoted=self.temp();
      self.line(format!("{promoted} = zext i1 {} to i64",reg(*source)));
      promoted
     }else{reg(*source)}
    }else{
     // Canonicalize the inactive bytes to zero; never read them as
     // active data based on a missing discriminant check.
     "0".into()
    };
    self.line(format!("{} = insertvalue {} {head}, {} {stored}, 1",
     reg(*dest),llvm(*sum),storage(*sum)));
   }
   Op::IsTag{dest,source,tag:expected}=>{
    let Kind::Sum(sum)=kind(*source)? else{
     return fail("tag check source not a sum");
    };
    // The tagged MIR verifier only accepts compiler-generated local
    // calls/constructors and ingress-validated parameters. Avoid a
    // redundant second range trap at each case dispatch.
    let tag=self.tag_raw(*source,sum);
    self.line(format!(
     "{} = icmp eq i8 {tag}, {expected}",reg(*dest)
    ));
   }
   Op::Payload{dest,source,variant}=>{
    let Kind::Sum(sum)=kind(*source)? else{
     return fail("tagged payload source not a sum");
    };
    // tagged::lower runs verify_payload_tags() before this writer.
    // Every extract is dominated by either a constructed tag or a
    // successful IsTag branch. A second per-extract trap would add a
    // redundant tag read, compare and branch on the hot match path.
    let expected_kind=variant.payload(sum)
     .ok_or_else(||CodegenError("invalid payload variant".into()))?
     .ok_or_else(||CodegenError("variant has no payload".into()))?;
    if kind(*dest)?!=Kind::Scalar(expected_kind){
     return fail("invalid native tagged payload destination");
    }
    if expected_kind==Scalar::Bool&&wide(sum){
     let extracted=self.temp();
     self.line(format!("{extracted} = extractvalue {} {}, 1",
      llvm(sum),reg(*source)));
     self.line(format!("{} = trunc i64 {extracted} to i1",reg(*dest)));
    }else{
     self.line(format!("{} = extractvalue {} {}, 1",
      reg(*dest),llvm(sum),reg(*source)));
    }
   }
  }
  Ok(())
 }
 fn function(&mut self,function:&FunctionMir,
  all:&HashMap<String,Signature>
 )->Result<()>{
  let output=kind_ty(function.signature.result);
  let name=symbol(&function.name)?;
  let inputs=function.parameters.iter().zip(&function.signature.parameters)
   .map(|(r,ty)|format!("{} {}",kind_ty(*ty),reg(*r)))
   .collect::<Vec<_>>().join(", ");
  self.lines.push(format!("define {output} @{name}({inputs}) {{"));
  self.block_tails.clear();
  self.label("entry");
  // The MIR payload verifier relies on a TWO-tag sum domain: the
  // false edge of IsTag(0) proves 1 and vice versa. Validate native
  // aggregate parameter discriminants ONCE at the function boundary
  // so malformed externally-supplied tags (e.g. 2) cannot bypass the
  // proof and trigger extraction of inactive payload bytes.
  for (param,kind) in function.parameters.iter()
   .zip(function.signature.parameters.iter()){
   if let Kind::Sum(sum)=kind{
    // tag() performs the bounds check and branches to the success
    // continuation. Do not add a second identical test here.
    self.tag(*param,*sum);
   }
  }
  self.line("br label %bb0");
  // Phi nodes in loop headers reference a later-emitted backedge.
  // Defer their textual incoming-label resolution until all LLVM
  // predecessor tails have been recorded by the full function pass.
  let mut pending=Vec::<(usize,Reg,Vec<(Block,Reg)>)>::new();
  for (i,block) in function.blocks.iter().enumerate(){
   self.label(format!("bb{i}"));
   for op in &block.operations{
    if let Op::Phi{dest,sources}=op{
     let line=self.lines.len();
     self.lines.push(String::new());
     pending.push((line,*dest,sources.clone()));
    }else{
     self.operation(function,op,all)?;
    }
   }
   // Capture the final LLVM label after zero or more overflow/tag
   // safety splits, BEFORE emitting the MIR terminator from it.
   let actual_tail=self.current_label.clone();
   match block.exit.as_ref().ok_or_else(||
    CodegenError("unterminated tagged LLVM block".into())
   )?{
    Exit::Return(result)=>self.line(format!(
     "ret {output} {}",reg(*result)
    )),
    Exit::ReturnUnit=>self.line("ret void"),
    Exit::Jump(target)=>self.line(format!("br label %bb{}",target.0)),
    Exit::Branch{cond,yes,no}=>self.line(format!(
     "br i1 {}, label %bb{}, label %bb{}",
     reg(*cond),yes.0,no.0
    )),
   }
   self.block_tails.insert(i,actual_tail);
  }
  for (line,dest,sources) in pending{
   let kind=*function.kinds.get(dest.0).ok_or_else(||
    CodegenError("invalid LLVM Phi destination kind".into())
   )?;
   let incoming=sources.iter().map(|(block,source)|{
    let label=self.block_tails.get(&block.0).ok_or_else(||
     CodegenError("missing loop Phi predecessor LLVM tail".into())
    )?;
    Ok(format!("[ {}, %{} ]",reg(*source),label))
   }).collect::<Result<Vec<_>>>()?.join(", ");
   self.lines[line]=format!("  {} = phi {} {incoming}",
    reg(dest),kind_ty(kind));
  }
  self.lines.push("}".into());
  Ok(())
 }
}
pub fn emit_ir(program:&Program)->Result<String>{
 // No silent conversion of aggregate Option/Result to the existing
 // scalar backend; require the whole compilation unit to use the
 // same explicit tagged ABI profile.
 let functions=tagged::lower(program).map_err(|e|CodegenError(e.0))?;
 let mut all=HashMap::new();
 for function in &functions{
  symbol(&function.name)?;
  for kind in function.kinds.iter().chain(function.signature.parameters.iter())
   .chain(std::iter::once(&function.signature.result)){
   if let Kind::Sum(sum)=kind{validate_sum_layout(*sum)?;}
  }
  all.insert(function.name.clone(),function.signature.clone());
 }
 let main=functions.iter().find(|f|f.name=="main").ok_or_else(||
  CodegenError("tagged program requires main".into())
 )?;
 if !main.parameters.is_empty(){
  return fail("tagged main must be parameterless");
 }
 let mut writer=Writer::new();
 writer.lines.extend([
  "; ucell native explicit-tag Option/Result bootstrap; private ABI",
  "declare void @llvm.trap()",
  "declare { i64, i1 } @llvm.sadd.with.overflow.i64(i64,i64)",
  "declare { i64, i1 } @llvm.uadd.with.overflow.i64(i64,i64)",
  "declare { i64, i1 } @llvm.ssub.with.overflow.i64(i64,i64)",
  "declare { i64, i1 } @llvm.usub.with.overflow.i64(i64,i64)",
  "declare { i64, i1 } @llvm.smul.with.overflow.i64(i64,i64)",
  "declare { i64, i1 } @llvm.umul.with.overflow.i64(i64,i64)",
 ].iter().map(|line|(*line).to_string()));
 for function in &functions{
  writer.function(function,&all)?;
 }
 let result=main.signature.result;
 // An executable may have a scalar OR tagged native main even when
 // another function in the same module uses tagged aggregates.
 // Scalar-main exit behavior matches the original scalar backend;
 // tagged-main returns zero for success, one for None/Err.
 writer.lines.push("define i32 @main() {".into());
 writer.label("entry");
 match result{
  Kind::Unit=>{
   writer.line("call void @ucell_main()");
   writer.line("ret i32 0");
  }
  Kind::Scalar(kind)=>{
   writer.line(format!(
    "%exitresult = call {} @ucell_main()",scalar(kind)
   ));
   match kind{
    Scalar::Bool=>
     writer.line("%exitstatus = zext i1 %exitresult to i32"),
    Scalar::I64|Scalar::U64=>
     writer.line("%exitstatus = trunc i64 %exitresult to i32"),
   }
   writer.line("ret i32 %exitstatus");
  }
  Kind::Sum(sum)=>{
   writer.line(format!(
    "%exitresult = call {} @ucell_main()",llvm(sum)
   ));
   writer.line(format!(
    "%exittag = extractvalue {} %exitresult, 0",llvm(sum)
   ));
   writer.line(format!(
    "%exitok = icmp eq i8 %exittag, {}",sum.successful_tag()
   ));
   let bad_tag=writer.temp();
   writer.line(format!("{bad_tag} = icmp ugt i8 %exittag, 1"));
   writer.check_or_trap(&bad_tag);
   writer.line("br i1 %exitok, label %exit_success, label %exit_failure");
   writer.label("exit_success");
   writer.line("ret i32 0");
   writer.label("exit_failure");
   writer.line("ret i32 1");
  }
 }
 writer.lines.push("}".into());
 Ok(writer.lines.join("\n")+"\n")
}
/// Emit a compiler-private, type-checked nested constant as native
/// LLVM global byte storage, together with its structural type identity.
///
/// This is a concrete AST -> canonical layout -> native data bridge.
/// It is NOT executable nested SSA lowering: no unchecked aggregate
/// extraction or cross-CodeImage pointer escape is permitted here.
/// The result can be inserted into a linked LLVM module with a
/// collision-free symbol name supplied by the caller.
pub fn emit_inline_constant(name:&str,ty:&Type,expr:&Expr)->Result<String>{
 let prefix=symbol(name)?;
 let shape=ValueShape::parse(ty)
  .map_err(|e|CodegenError(format!("inline constant shape: {}",e.0)))?;
 let layout=shape.layout()
  .map_err(|e|CodegenError(format!("inline constant layout: {}",e.0)))?;
 let (descriptor,bytes)=constant_expr(ty,expr)
  .map_err(|e|CodegenError(format!("inline constant expression: {}",e.0)))?;
 if bytes.len()!=layout.size{
  return fail("inline constant bytes do not match declared layout");
 }
 let format_bytes=|bytes:&[u8]|bytes.iter()
  .map(|value|format!("i8 {value}")).collect::<Vec<_>>().join(", ");
 let type_bytes=descriptor.as_bytes();
 Ok(format!(
  "@{prefix}_inline_data = private unnamed_addr constant [{size} x i8] [{data}], align {align}\n\
   @{prefix}_inline_type = private unnamed_addr constant [{type_size} x i8] [{types}], align 1\n",
  size=bytes.len(),data=format_bytes(&bytes),align=layout.align,
  type_size=type_bytes.len(),types=format_bytes(type_bytes)
 ))
}
#[cfg(test)]
mod tests{
 use super::*;
 use ucellc_parser::parse;
 #[test]
 fn nested_cer_constant_emits_exact_private_llvm_byte_globals(){
  use ucellc_parser::{Item,Statement};
  let program=parse(
   "fn main()->Option<Result<u64,bool>>{return Some(Ok(18446744073709551615));}"
  ).unwrap();
  let Item::Function(main)=&program.items[0] else{panic!("expected function");};
  let Statement::Return(Some(expr))=&main.body[0] else{panic!("return");};
  let ir=emit_inline_constant("payload",main.output.as_ref().unwrap(),expr).unwrap();
  assert!(ir.contains(
   "@ucell_payload_inline_data = private unnamed_addr constant [24 x i8]"
  ),"{ir}");
  assert!(ir.contains("align 8"),"{ir}");
  assert!(ir.contains("i8 1"),"{ir}");
  assert!(ir.contains("i8 255"),"{ir}");
  assert!(ir.contains("@ucell_payload_inline_type = private unnamed_addr constant"),"{ir}");
  assert!(!ir.contains("inttoptr"),"{ir}");
  assert!(!ir.contains("bitcast"),"{ir}");
 }
 #[test]
 fn native_inline_constant_rejects_dynamic_values_and_wrong_shapes(){
  use ucellc_parser::{Item,Statement};
  for source in [
   "fn main()->Option<Result<u64,bool>>{return Some(Ok(false));}",
   "fn main()->Option<i64>{return Some(unknown);}",
   "fn main()->Option<i64>{return Some(3+4);}",
  ]{
   let parsed=parse(source).unwrap();
   let Item::Function(f)=&parsed.items[0] else{panic!("function");};
   let Statement::Return(Some(expr))=&f.body[0] else{panic!("return");};
   assert!(emit_inline_constant("payload",f.output.as_ref().unwrap(),expr).is_err());
  }
  let parsed=parse("fn main()->Option<i64>{return Some(1);}").unwrap();
  let Item::Function(f)=&parsed.items[0] else{panic!("function");};
  let Statement::Return(Some(expr))=&f.body[0] else{panic!("return");};
  assert!(emit_inline_constant("unsafe$name",f.output.as_ref().unwrap(),expr).is_err());
 }
 #[test]
 fn contextual_sum_constructors_reach_monomorphized_native_calls(){
  let source=
   "fn forward<T>(x:Option<T>)->Option<T>{return x;} \
    fn pass<T,E>(x:Result<T,E>)->Result<T,E>{return x;} \
    fn a()->Option<u64>{return forward(Some(7));} \
    fn b()->Result<u64,bool>{return pass(Ok(7));} \
    fn main()->Result<u64,bool>{return b();}";
  let ir=emit_ir(&parse(source).unwrap()).unwrap();
  assert!(ir.contains("define { i8, i64 } @ucell___ucell_mono_forward__u64"),"{ir}");
  assert!(ir.contains("define { i8, i64 } @ucell___ucell_mono_pass__u64_bool"),"{ir}");
  assert!(ir.contains("call { i8, i64 } @ucell___ucell_mono_forward__u64"),"{ir}");
  assert!(ir.contains("call { i8, i64 } @ucell___ucell_mono_pass__u64_bool"),"{ir}");
 }
 #[test]
 fn native_shallow_sum_abi_agrees_with_recursive_nested_layout_planner(){
  for sum in [
   Sum::Option(Scalar::Bool),Sum::Option(Scalar::I64),
   Sum::Option(Scalar::U64),
   Sum::Result(Scalar::Bool,Scalar::Bool),
   Sum::Result(Scalar::I64,Scalar::Bool),
   Sum::Result(Scalar::Bool,Scalar::U64),
   Sum::Result(Scalar::U64,Scalar::I64),
  ]{
   validate_sum_layout(sum).unwrap();
   let shape=sum.value_shape();
   let layout=shape.layout().unwrap();
   assert_eq!(layout.payload_offset,Some(if wide(sum){8}else{1}));
   assert_eq!(layout.size,if wide(sum){16}else{2});
  }
 }
 #[test]
 fn generic_option_and_result_specializations_use_concrete_native_llvm_abi(){
  let source=r#"
   fn boxed<T>(value:T)->Option<T>{return Some(value);}
   fn forward<T>(value:Option<T>)->Option<T>{return value;}
   fn pass<T,E>(value:Result<T,E>)->Result<T,E>{return value;}
   fn main()->Option<u64>{
    first:Option<u64>=boxed(7);
    next:Option<u64>=forward(first);
    result:Result<u64,bool>=Ok(12);
    unused:Result<u64,bool>=pass(result);
    return next;
   }
  "#;
  let ir=emit_ir(&parse(source).unwrap()).unwrap();
  assert!(ir.contains(
   "define { i8, i64 } @ucell___ucell_mono_boxed__u64(i64 %r0)"
  ),"{ir}");
  assert!(ir.contains(
   "define { i8, i64 } @ucell___ucell_mono_forward__u64({ i8, i64 } %r0)"
  ),"{ir}");
  assert!(ir.contains(
   "define { i8, i64 } @ucell___ucell_mono_pass__u64_bool({ i8, i64 } %r0)"
  ),"{ir}");
  assert!(ir.contains("call { i8, i64 } @ucell___ucell_mono_boxed__u64("),"{ir}");
  assert!(ir.contains("call { i8, i64 } @ucell___ucell_mono_forward__u64("),"{ir}");
  assert!(ir.contains("call { i8, i64 } @ucell___ucell_mono_pass__u64_bool("),"{ir}");
  // No runtime type parameter or dictionary is passed to the native ABI.
  assert!(!ir.contains("@ucell_boxed("),"{ir}");
  assert!(!ir.contains("@ucell_forward("),"{ir}");
  assert!(!ir.contains("@ucell_pass("),"{ir}");
 }
 #[test]
 fn unit_helpers_in_tagged_program_emit_void_calls_and_returns(){
  let source=r#"
   fn consume(x:Result<i64,bool>) {
    case x of
     Ok(n) -> begin return; end;
     Err(e) -> begin return; end
    end
   }
   fn noop(){}
   fn main()->Result<i64,bool>{
    value:Result<i64,bool>=Ok(5);
    consume(value);
    noop();
    return value;
   }
  "#;
  let ir=emit_ir(&parse(source).unwrap()).unwrap();
  assert!(ir.contains("define void @ucell_consume({ i8, i64 } %r0)"),"{ir}");
  assert!(ir.contains("define void @ucell_noop()"),"{ir}");
  assert!(ir.contains("call void @ucell_consume({ i8, i64 } %r"),"{ir}");
  assert!(ir.contains("call void @ucell_noop()"),"{ir}");
  assert!(ir.contains("ret void"),"{ir}");
  assert!(ir.contains("define { i8, i64 } @ucell_main()"),"{ir}");
 }
 #[test]
 fn unit_main_can_share_llvm_module_with_option_result_functions(){
  let source=
   "fn producer()->Result<i64,bool>{return Ok(7);} \
    fn consume(x:Result<i64,bool>){case x of Ok(v) -> begin return; end; Err(e) -> begin return; end end} \
    fn main(){consume(producer());}";
  let ir=emit_ir(&parse(source).unwrap()).unwrap();
  assert!(ir.contains("define void @ucell_main()"),"{ir}");
  assert!(ir.contains("call { i8, i64 } @ucell_producer()"),"{ir}");
  assert!(ir.contains("call void @ucell_consume({ i8, i64 } %r"),"{ir}");
  assert!(ir.contains("define i32 @main()"),"{ir}");
  assert!(ir.contains("call void @ucell_main()"),"{ir}");
  assert!(ir.contains("ret i32 0"),"{ir}");
 }
 #[test]
 fn uniform_sum_phi_proof_emits_typed_native_aggregate_extract(){
  use tagged::{BasicBlock,Exit,Op,Kind,Scalar,Sum,Variant,Block,Reg,Signature,FunctionMir};
  let sum=Sum::Option(Scalar::I64);
  let signature=Signature{
   parameters:vec![Kind::Scalar(Scalar::Bool)],
   result:Kind::Scalar(Scalar::I64),
  };
  let mut signatures=HashMap::new();
  signatures.insert("checked".to_string(),signature.clone());
  let f=FunctionMir{
   name:"checked".to_string(),signature,
   kinds:vec![
    Kind::Scalar(Scalar::Bool),Kind::Scalar(Scalar::I64),
    Kind::Sum(sum),Kind::Scalar(Scalar::I64),Kind::Sum(sum),
    Kind::Sum(sum),Kind::Scalar(Scalar::I64)
   ],
   parameters:vec![Reg(0)],
   blocks:vec![
    BasicBlock{operations:vec![],
     exit:Some(Exit::Branch{cond:Reg(0),yes:Block(1),no:Block(2)})},
    BasicBlock{operations:vec![
     Op::ConstI64{dest:Reg(1),value:3},
     Op::Make{dest:Reg(2),sum,variant:Variant::Some,payload:Some(Reg(1))}
    ],exit:Some(Exit::Jump(Block(3)))},
    BasicBlock{operations:vec![
     Op::ConstI64{dest:Reg(3),value:4},
     Op::Make{dest:Reg(4),sum,variant:Variant::Some,payload:Some(Reg(3))}
    ],exit:Some(Exit::Jump(Block(3)))},
    BasicBlock{operations:vec![
     Op::Phi{dest:Reg(5),sources:vec![
      (Block(1),Reg(2)),(Block(2),Reg(4))
     ]},
     Op::Payload{dest:Reg(6),source:Reg(5),variant:Variant::Some}
    ],exit:Some(Exit::Return(Reg(6)))}
   ]
  };
  tagged::verify(&f,&signatures).unwrap();
  let mut writer=Writer::new();
  writer.function(&f,&signatures).unwrap();
  let ir=writer.lines.join("\n");
  assert!(ir.contains("%r5 = phi { i8, i64 }"),"{ir}");
  assert!(ir.contains("%r6 = extractvalue { i8, i64 } %r5, 1"),"{ir}");
  // Each matching predecessor must supply an aggregate, not a
  // scalar payload or the wrong native calling convention.
  assert!(ir.contains("[ %r2, %bb1 ]"),"{ir}");
  assert!(ir.contains("[ %r4, %bb2 ]"),"{ir}");
 }
 #[test]
 fn tagged_native_entrypoint_rejects_missing_or_parameterized_main(){
  assert!(emit_ir(&parse(
   "fn helper()->Option<i64>{return Some(1);}"
  ).unwrap()).is_err());
  assert!(emit_ir(&parse(
   "fn main(value:i64)->Option<i64>{return Some(value);}"
  ).unwrap()).is_err());
  assert!(emit_ir(&parse(
   "fn helper()->Option<i64>{return Some(1);} \
    fn main()->Option<i64>{return helper();}"
  ).unwrap()).is_ok());
 }
 #[test]
 fn full_width_u64_survives_mixed_scalar_and_tagged_native_calls(){
  let ast=parse(
   "fn max()->u64{return 18446744073709551615;} \
    fn main()->Result<u64,bool>{n:u64=max();case n of 18446744073709551615 -> begin return Ok(n); end; _ -> begin return Err(true); end end}"
  ).unwrap();
  let ir=emit_ir(&ast).unwrap();
  assert!(ir.contains("define i64 @ucell_max()"),"{ir}");
  assert!(ir.contains("18446744073709551615"),"{ir}");
  assert!(ir.contains("icmp eq i64"),"{ir}");
  assert!(ir.contains("define { i8, i64 } @ucell_main()"),"{ir}");
  assert!(ir.contains("call i64 @ucell_max()"),"{ir}");
 }
 #[test]
 fn guarded_division_and_remainder_emit_preconditions_before_llvm_ops(){
  let src=
   "fn div(a:i64,b:i64)->i64{return a/b;} \
    fn rem(a:u64,b:u64)->u64{return a%b;} \
    fn main()->Result<i64,bool>{return Ok(div(10,2));}";
  let ir=emit_ir(&parse(src).unwrap()).unwrap();
  assert!(ir.contains("icmp eq i64"));
  assert!(ir.contains("icmp eq i64 %r0, -9223372036854775808"));
  assert!(ir.contains("sdiv i64"));
  assert!(ir.contains("urem i64"));
  assert!(ir.contains("call void @llvm.trap()"));
 }
 #[test]
 fn native_ordering_emits_signed_or_unsigned_comparisons(){
  let src=
   "fn lower(a:u64,b:u64)->bool{return a<b;} \
    fn higher(a:i64,b:i64)->bool{return a>=b;} \
    fn main()->Option<i64>{if lower(1,2) -> begin return Some(3); end end  \
    return None();}";
  let ir=emit_ir(&parse(src).unwrap()).unwrap();
  assert!(ir.contains("icmp ult i64"));
  assert!(ir.contains("icmp sge i64"));
 }
 #[test]
 fn payload_wildcard_emits_no_llvm_aggregate_data_extract(){
  let src=
   "fn check(input:Result<i64,bool>)->Result<i64,bool>{ \
    case input of Ok(_) -> begin return Ok(2); end; Err(_) -> begin return Err(false); end end} \
    fn main()->Result<i64,bool>{return check(Ok(10));}";
  let ir=emit_ir(&parse(src).unwrap()).unwrap();
  // Tags must be checked, but the discarded data field is not read.
  assert!(ir.contains("icmp eq i8"));
  assert!(ir.contains("extractvalue { i8, i64 }"));
  assert!(!ir.lines().any(|line|
   line.contains("extractvalue { i8, i64 }") &&
   line.trim_end().ends_with(", 1")
  ));
 }
 #[test]
 fn direct_tagged_constructor_match_emits_native_branch_and_extract(){
  let source=r#"
   fn selected()->Option<i64>{
    case Some(5) of
     Some(n) -> begin return Some(n+1); end;
     None -> begin return None(); end
    end
   }
   fn rejected()->Result<i64,bool>{
    case Err(true) of
     Ok(n) -> begin return Ok(n); end;
     Err(flag) -> begin return Err(flag); end
    end
   }
   fn main()->Option<i64>{return selected();}
  "#;
  let ir=emit_ir(&parse(source).unwrap()).unwrap();
  assert!(ir.contains("define { i8, i64 } @ucell_selected"));
  assert!(ir.contains("define { i8, i64 } @ucell_rejected"));
  assert!(ir.contains("icmp eq i8"));
  assert!(ir.contains("br i1"));
 }
 #[test]
 fn option_and_result_match_lower_to_tag_branches_and_payload_extract(){
  let source=
   "fn choose(x:Option<i64>)->Option<i64>{ \
      case x of Some(n) -> begin return Some(n+1); end; None() -> begin return None(); end end} \
    fn check(x:Result<i64,bool>)->Result<i64,bool>{ \
      case x of Ok(n) -> begin return Ok(n); end; Err(e) -> begin return Err(e); end end} \
    fn main()->Option<i64>{return choose(Some(4));}";
  let ir=emit_ir(&parse(source).unwrap()).unwrap();
  assert!(ir.contains("define { i8, i64 } @ucell_choose"));
  assert!(ir.contains("define { i8, i64 } @ucell_check"));
  assert!(ir.contains("icmp eq i8"));
  assert!(ir.contains("br i1 %r"));
  assert!(ir.contains("extractvalue { i8, i64 }"));
 }
 #[test]
 fn scalar_match_inside_result_return_uses_real_llvm_branches(){
  let source=
   "fn main()->Result<i64,bool>{n:i64=2; \
    case n of 1 -> begin return Ok(7); end; \
              2 -> begin return Ok(8); end; \
              _ -> begin return Err(true); end end }";
  let ir=emit_ir(&parse(source).unwrap()).unwrap();
  assert!(ir.contains("icmp eq i64"));
  assert!(ir.matches("br i1 %r").count()>=2);
  assert!(ir.contains("ret { i8, i64 }"));
 }
 #[test]
 fn conditional_and_match_fallthrough_emit_forward_llvm_jumps(){
  let source=
   "fn main()->Option<i64>{x:i64=3; \
    if x==1  -> begin a:i64=2; end end  \
    case x of 1 -> begin end; _ -> begin b:i64=4; end end \
    return Some(x);}";
  let ir=emit_ir(&parse(source).unwrap()).unwrap();
  assert!(ir.matches("br label %bb").count()>=3);
  assert!(ir.contains("ret { i8, i64 }"));
 }
 #[test]
 fn mixed_scalar_and_tagged_llvm_functions_share_exact_call_abi(){
  let source=
   "fn twice(v:i64)->i64{return v+v;} \
    fn load()->Result<i64,bool>{return Ok(twice(21));} \
    fn main()->Result<i64,bool>{n:i64=load()?;return Ok(twice(n));}";
  let ir=emit_ir(&parse(source).unwrap()).unwrap();
  assert!(ir.contains("define i64 @ucell_twice(i64 %r0)"));
  assert!(ir.contains("call i64 @ucell_twice(i64 %r"));
  assert!(ir.contains("define { i8, i64 } @ucell_load()"));
  assert!(ir.contains("call { i8, i64 } @ucell_load()"));
 }
 #[test]
 fn mixed_program_with_scalar_main_keeps_original_scalar_exit_code(){
  let source=
   "fn helper()->Option<i64>{return Some(2);} \
    fn main()->i64{return 5;}";
  let ir=emit_ir(&parse(source).unwrap()).unwrap();
  assert!(ir.contains("define { i8, i64 } @ucell_helper()"));
  assert!(ir.contains("define i64 @ucell_main()"));
  assert!(ir.contains("%exitresult = call i64 @ucell_main()"));
  assert!(ir.contains("%exitstatus = trunc i64 %exitresult to i32"));
 }
 #[test]
 fn variant_arguments_and_parameter_propagation_preserve_sum_identity(){
  let ast=parse(
   "fn unwrap(input:Option<i64>)->Option<i64>{ \
     number:i64=input?;return Some(number+1); } \
    fn main()->Option<i64>{return unwrap(Some(7));}"
  ).unwrap();
  let ir=emit_ir(&ast).unwrap();
  assert!(ir.contains(
   "define { i8, i64 } @ucell_unwrap({ i8, i64 } %r0)"
  ));
  assert!(ir.contains(
   "call { i8, i64 } @ucell_unwrap({ i8, i64 } %r"
  ));
  assert!(ir.contains("icmp eq i8"));
  assert!(ir.contains("extractvalue { i8, i64 }"));
  assert!(ir.contains("exit_success:\n  ret i32 0"));
 }
 #[test]
 fn native_tagged_parameters_and_locals_keep_aggregate_llvm_signature(){
  let ast=parse(
   "fn read()->Result<i64,bool>{return Ok(7);} \
    fn forward(input:Result<i64,bool>)->Result<i64,bool>{return input;} \
    fn main()->Result<i64,bool>{ \
      value:Result<i64,bool>=read(); \
      passed:Result<i64,bool>=forward(value); \
      n:i64=passed?;return Ok(n+5);}"
  ).unwrap();
  let llvm=emit_ir(&ast).unwrap();
  assert!(llvm.contains(
   "define { i8, i64 } @ucell_forward({ i8, i64 } %r0)"
  ));
  assert!(llvm.contains(
   "call { i8, i64 } @ucell_forward({ i8, i64 } %r"
  ));
  assert!(llvm.contains("extractvalue { i8, i64 }"));
  assert!(llvm.contains("ret { i8, i64 } %r0"));
 }
 #[test]
 fn tagged_llvm_uses_checked_mul_sub_and_integer_conditions(){
  let ast=parse("fn main()->Result<i64,bool>{ \
   if 4==4 -> begin return Ok(7*3-9); end; _ -> begin return Err(true); end end  }").unwrap();
  let ir=emit_ir(&ast).unwrap();
  assert!(ir.contains("@llvm.smul.with.overflow.i64"));
  assert!(ir.contains("@llvm.ssub.with.overflow.i64"));
  assert!(ir.contains("icmp eq i64"));
  assert!(ir.contains("insertvalue { i8, i64 }"));
 }
 #[test]
 fn successful_tagged_main_is_process_success_not_payload_exit_status(){
  let ast=parse("fn main()->Result<i64,bool>{return Ok(12);}")
   .unwrap();
  let ir=emit_ir(&ast).unwrap();
  assert!(ir.contains("exit_success:\n  ret i32 0"));
  assert!(ir.contains("exit_failure:\n  ret i32 1"));
  assert!(!ir.contains("trunc i64 %exitpayload to i32"));
 }
 #[test]
 fn llvm_result_try_produces_aggregate_returns_and_early_exit(){
  let ast=parse("fn read()->Result<i64,bool>{return Ok(7);} \
   fn main()->Result<i64,bool>{n:i64=read()?;return Ok(n+1);}")
   .unwrap();
  let ir=emit_ir(&ast).unwrap();
  assert!(ir.contains("define { i8, i64 } @ucell_read()"));
  assert!(ir.contains("extractvalue { i8, i64 }"));
  assert!(ir.contains("br i1 %r"));
  assert!(ir.contains("ret { i8, i64 }"));
  assert!(ir.contains("@llvm.sadd.with.overflow.i64"));
  assert!(ir.contains("define i32 @main()"));
 }
 #[test]
 fn option_bool_tags_and_payload_keep_independent_bits(){
  let ast=parse("fn main()->Option<bool>{return Some(true);}")
   .unwrap();
  let ir=emit_ir(&ast).unwrap();
  assert!(ir.contains("define { i8, i1 } @ucell_main()"));
  assert!(ir.contains("insertvalue { i8, i1 }"));
 }
 #[test]
 fn match_phi_uses_post_check_llvm_predecessors_from_both_arms(){
  let ast=parse(r#"
   fn main()->Result<i64,bool>{
    count:i64=0;
    result:Result<i64,bool>=Ok(3);
    case result of
     Ok(n) -> begin count=n+1; end;
     Err(e) -> begin count=count+9; end
    end
    return Ok(count);
   }
  "#).unwrap();
  let ir=emit_ir(&ast).unwrap();
  let phi=ir.lines().find(|line|line.contains(" = phi i64 ")).unwrap();
  assert_eq!(phi.matches("%tagok").count(),2,"{phi}");
  assert!(!phi.contains("%bb"),"{phi}");
 }
 #[test]
 fn tagged_llvm_output_is_stable_across_randomized_local_maps(){
  let ast=parse(r#"
   fn main()->Option<i64>{
    cherry:i64=2;
    banana:i64=3;
    apple:i64=4;
    if true -> begin
     cherry+=1;
     banana+=2;
     apple+=3;
     end; _ -> begin
     cherry+=4;
     banana+=5;
     apple+=6;
     end end
    return Some(cherry+banana+apple);
   }
  "#).unwrap();
  let original=emit_ir(&ast).unwrap();
  for _ in 0..16{
   assert_eq!(emit_ir(&ast).unwrap(),original,
    "native LLVM IR must not depend on randomized HashMap seeds");
  }
 }
 #[test]
 fn native_boolean_short_circuit_routes_call_only_through_rhs_block(){
  let ast=parse(r#"
   fn touch()->bool{return true;}
   fn both(flag:bool)->bool{return flag andalso touch();}
   fn either(flag:bool)->bool{return flag orelse touch();}
   fn main()->bool{return either(false);}
  "#).unwrap();
  let ir=emit_ir(&ast).unwrap();
  for name in ["both","either"]{
   let begin=ir.find(&format!("define i1 @ucell_{name}(")).unwrap();
   let finish=ir[begin..].find("\n}\n").unwrap()+begin;
   let body=&ir[begin..finish];
   assert!(body.contains("br i1 %r0, label %bb"),
    "short circuit does not branch before RHS: {body}");
   assert!(body.contains("call i1 @ucell_touch()"));
   assert!(body.contains(" = phi i1 [ "));
   assert_eq!(body.matches("call i1 @ucell_touch()").count(),1);
  }
 }
 #[test]
 fn short_circuit_try_propagation_has_separate_result_early_return(){
  let ast=parse(r#"
   fn predicate()->Result<bool,bool>{return Ok(true);}
   fn evaluate(flag:bool)->Result<bool,bool>{
    return Ok(flag andalso predicate()?);
   }
   fn main()->Result<bool,bool>{return evaluate(true);}
  "#).unwrap();
  let ir=emit_ir(&ast).unwrap();
  let start=ir.find("define { i8, i1 } @ucell_evaluate(").unwrap();
  let stop=ir[start..].find("\n}\n").unwrap()+start;
  let body=&ir[start..stop];
  assert!(body.contains(" = phi i1 [ "));
  assert!(body.contains("call { i8, i1 } @ucell_predicate()"));
  assert!(body.matches("ret { i8, i1 }").count()>=2);
 }
 #[test]
 fn break_exit_phi_uses_real_checked_llvm_predecessors(){
  let ast=parse(r#"
   fn main()->Option<i64>{
    count:i64=1;
    while count<10{
     count+=2;
     if count>=5 -> begin count+=1;break; end end
     count+=1;
    }
    return Some(count);
   }
  "#).unwrap();
  let ir=emit_ir(&ast).unwrap();
  let phi=ir.lines().filter(|line|line.contains(" = phi i64 "))
   .collect::<Vec<_>>();
  assert!(phi.len()>=2,"{ir}");
  assert!(phi.iter().any(|line|line.contains("%tagok")),
   "the checked break predecessor should be a post-trap label");
  assert!(ir.contains("br label %bb1"));
 }
 #[test]
 fn multiple_continue_paths_emit_all_backedge_phi_operands(){
  let ast=parse(r#"
   fn main()->i64{
    i:i64=0;
    while i<5{
     i+=1;
     if i==2 -> begin i+=1;continue; end end
     if i==4 -> begin i+=1;continue; end end
     i+=1;
    }
    return i;
   }
  "#).unwrap();
  let ir=emit_ir(&ast).unwrap();
  let phi=ir.lines().find(|line|line.contains(" = phi i64 "))
   .expect("header Phi with multiple continue sources");
  assert_eq!(phi.matches("[").count(),4,"{phi}");
  assert!(phi.contains("%bb0"));
  assert!(phi.contains("%tagok"));
 }
 #[test]
 fn while_loop_llvm_phi_resolves_forward_referenced_backedge(){
  let ast=parse(r#"
   fn main()->Option<i64>{
    i:i64=0;
    result:Option<i64>=None();
    while i<4{
     i+=1;
     result=Some(i);
    }
    return result;
   }
  "#).unwrap();
  let ir=emit_ir(&ast).unwrap();
  assert!(ir.contains(" = phi i64 [ "));
  assert!(ir.contains(" = phi { i8, i64 } [ "));
  let phis=ir.lines().filter(|line|line.contains(" = phi ")).collect::<Vec<_>>();
  assert_eq!(phis.len(),2);
  assert!(phis.iter().all(|line|line.contains("%bb0")&&
   line.contains("%tagok")),"{phis:?}");
  assert!(!ir.contains("UCELL_PENDING"));
 }
 #[test]
 fn while_loop_with_short_circuit_condition_has_backedge_phi(){
  let ast=parse(r#"
   fn active(i:i64)->bool{return i<4;}
   fn main()->i64{
    i:i64=0;
    while (i<3) andalso active(i){i+=1;}
    return i;
   }
  "#).unwrap();
  let ir=emit_ir(&ast).unwrap();
  assert!(ir.contains(" = phi i64 [ "));
  assert!(ir.contains(" = phi i1 [ "));
 }
 #[test]
 fn phi_uses_real_llvm_predecessor_after_checked_arithmetic_split(){
  let ast=parse(r#"
   fn main()->Option<i64>{
    result:i64=1;
    if true -> begin
     result+=3;
     end; _ -> begin
     result-=7;
     end end
    return Some(result);
   }
  "#).unwrap();
  let ir=emit_ir(&ast).unwrap();
  let phi=ir.lines().find(|line|line.contains(" = phi i64 ")).unwrap();
  // Checked add/sub inserts trap + continuation labels before the
  // outgoing jump. The predecessor is tagokN, NOT the original bbN.
  assert!(phi.matches("%tagok").count()>=2,"{phi}");
  assert!(!phi.contains("%bb"));
 }
 #[test]
 fn native_if_assignment_uses_scalar_and_sum_phi_at_join(){
  let src=r#"
   fn main()->Option<i64>{
    a:i64=1;
    b:Option<i64>=None();
    if true -> begin
     a=5;
     b=Some(a);
     end; _ -> begin
     a=8;
     b=None();
     end end
    case b of
     Some(v) -> begin return Some(v+a); end;
     None -> begin return Some(a); end
    end
   }
  "#;
  let ir=emit_ir(&parse(src).unwrap()).unwrap();
  assert!(ir.contains(" = phi i64 [ "));
  assert!(ir.contains(" = phi { i8, i64 } [ "));
  assert!(ir.contains(", %bb"));
 }
 #[test]
 fn match_tag_checks_are_raw_after_single_native_ingress_validation(){
  let ast=parse(r#"
   fn check(x:Option<i64>)->i64{
    case x of Some(n) -> begin return n; end; None -> begin return 0; end end
   }
   fn main()->Option<i64>{return Some(check(Some(8)));}
  "#).unwrap();
  let ir=emit_ir(&ast).unwrap();
  let start=ir.find("define i64 @ucell_check(").unwrap();
  let end=ir[start..].find("\n}\n").unwrap()+start;
  let function=&ir[start..end];
  assert_eq!(function.matches("icmp ugt i8").count(),1);
  assert_eq!(function.matches("call void @llvm.trap()").count(),1);
  assert_eq!(function.matches("icmp eq i8").count(),1);
  assert!(function.contains("extractvalue { i8, i64 } %r0, 1"));
 }
 #[test]
 fn native_match_phi_for_mutated_scalar_and_aggregate_locals(){
  let ast=parse(r#"
   fn main()->Result<i64,bool>{
    count:i64=0;
    state:Result<i64,bool>=Ok(2);
    case state of
     Ok(v) -> begin count=v+1; end;
     Err(e) -> begin count=9; end
    end
    return Ok(count);
   }
  "#).unwrap();
  let ir=emit_ir(&ast).unwrap();
  assert!(ir.contains(" = phi i64 [ "));
 }
 #[test]
 fn native_tagged_parameters_validate_discriminants_once_on_entry(){
  let ast=parse(r#"
   fn from_option(x:Option<i64>)->i64{
    case x of Some(n) -> begin return n; end; None -> begin return 0; end end
   }
   fn from_result(x:Result<i64,bool>)->i64{
    case x of Ok(n) -> begin return n; end; Err(e) -> begin return 0; end end
   }
   fn main()->Option<i64>{
    return Some(from_option(Some(4))+from_result(Ok(5)));
   }
  "#).unwrap();
  let ir=emit_ir(&ast).unwrap();
  for name in ["from_option","from_result"]{
   let start=ir.find(&format!("define i64 @ucell_{name}(")).unwrap();
   let end=ir[start..].find("\n}\n").unwrap()+start;
   let body=&ir[start..end];
   assert!(body.contains("icmp ugt i8"),"missing {name} ingress tag check");
   assert!(body.contains("call void @llvm.trap()"));
   // Entry validation permits cheap dominator-proven Payload extraction.
   let payload_line=body.find("extractvalue { i8, i64 } %r0, 1").unwrap();
   assert!(payload_line>body.find("icmp ugt i8").unwrap());
  }
 }
 #[test]
 fn verified_payload_extraction_emits_no_redundant_tag_guard(){
  let ast=parse(r#"
   fn unwrap(x:Option<i64>)->i64{
    case x of Some(n) -> begin return n; end; None -> begin return 0; end end
   }
   fn main()->Option<i64>{return Some(unwrap(Some(4)));}
  "#).unwrap();
  let ir=emit_ir(&ast).unwrap();
  // Sum-returning main has its own tag trap. Callee functions
  // validate aggregate arguments once at entry, not per extraction.
  let start=ir.find("define i64 @ucell_unwrap(").unwrap();
  let end=ir[start..].find("\n}\n").unwrap()+start;
  let body=&ir[start..end];
  assert!(body.contains("extractvalue { i8, i64 }"));
  assert!(body.contains("icmp eq i8"));
  assert_eq!(body.matches("call void @llvm.trap()").count(),1);
  assert!(body.contains("icmp ugt i8"));
  assert!(!body.contains("icmp ne i8"));
 }
 #[test]
 fn result_error_payload_is_propagated_without_collapsing_to_none(){
  let ast=parse("fn read()->Result<i64,bool>{return Err(true);} \
   fn main()->Result<u64,bool>{n:i64=read()?;return Ok(9);}")
   .unwrap();
  let ir=emit_ir(&ast).unwrap();
  // The sum tag was checked by the branch preceding the Err
  // extraction; no duplicate per-payload trap is required.
  assert!(ir.contains("icmp eq i8"));
  assert!(ir.contains("zext i1"));
  assert!(ir.contains("extractvalue { i8, i64 }"));
  assert!(!ir.contains("icmp ne i8"));
 }
}

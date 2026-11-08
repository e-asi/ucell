//! Bounded, compiler-owned inline Option/Result layout and value codec.
//!
//! Nested sums have a complete shape, variant slots, canonical little-
//! endian bytes, exact type descriptors and checked encode/decode.
//! Native shallow-sum LLVM code generation checks this layout planner,
//! but executable NESTED-SUM lowering, cross-platform FFI and a stable
//! cross-CodeImage ABI remain unimplemented. Never assume this codec
//! makes nested .cer functions native executable today.
//!
//! No sentinel integer represents None/Err: each tagged sum uses a
//! separate discriminant byte and preserves full scalar payload bits.
//! All nesting and layout sizes are explicitly bounded.
use ucellc_parser::{Type,Expr,Pattern};
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum SumVariant{None,Some,Ok,Err}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum ValueShape{
 I64,U64,Bool,
 Option(Box<ValueShape>),
 Result(Box<ValueShape>,Box<ValueShape>),
}
/// Typed value tree for the bounded, compiler-owned inline layout.
///
/// No native pointers, padding aliases or sentinel integers are used.
/// This is not a stable foreign ABI or a replacement for the LLVM
/// aggregate lowering. Every leaf retains its full scalar bit width.
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Value{
 I64(i64),U64(u64),Bool(bool),
 None,Some(Box<Value>),Ok(Box<Value>),Err(Box<Value>),
}
/// Selected payload of an explicit tagged value.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct VariantSlot<'a>{
 pub tag:u8,
 pub payload:Option<&'a ValueShape>,
 pub payload_offset:Option<usize>,
}
/// One pattern-bound value carries its exact recursive type with
/// the payload. No byte pointer or erased integer is allowed to escape
/// a successful variant match.
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct TypedBinding{
 pub name:String,
 pub shape:ValueShape,
 pub value:Value,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum PatternDecision{
 NoMatch,
 Matched(Option<TypedBinding>),
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Layout{
 pub size:usize,
 pub align:usize,
 pub tag_offset:Option<usize>,
 pub payload_offset:Option<usize>,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct LayoutError(pub String);
type Result<T>=std::result::Result<T,LayoutError>;
fn bad<T>(message:&str)->Result<T>{Err(LayoutError(message.into()))}
const MAX_DEPTH:usize=16;
const MAX_VALUE_SIZE:usize=4096;
fn round_up(value:usize,align:usize)->Result<usize>{
 let extra=align.checked_sub(1)
  .ok_or(LayoutError("invalid alignment".into()))?;
 value.checked_add(extra).map(|total|total&!extra)
  .ok_or(LayoutError("layout size overflow".into()))
}
impl ValueShape{
 pub fn parse(ty:&Type)->Result<Self>{
  fn inner(ty:&Type,depth:usize)->Result<ValueShape>{
   if depth>MAX_DEPTH{return bad("sum type nesting exceeds 16");}
   match (ty.name.as_str(),ty.arguments.as_slice()){
    ("i64",[])=>Ok(ValueShape::I64),
    ("u64",[])=>Ok(ValueShape::U64),
    ("bool",[])=>Ok(ValueShape::Bool),
    ("Option",[inner_ty])=>Ok(ValueShape::Option(
     Box::new(inner(inner_ty,depth+1)?)
    )),
    ("Result",[ok,error])=>Ok(ValueShape::Result(
     Box::new(inner(ok,depth+1)?),
     Box::new(inner(error,depth+1)?)
    )),
    _=>bad("unsupported scalar/sum value type or generic arity"),
   }
  }
  inner(ty,0)
 }
 pub fn layout(&self)->Result<Layout>{
  fn inner(shape:&ValueShape,depth:usize)->Result<Layout>{
   if depth>MAX_DEPTH{return bad("sum layout nesting exceeds 16");}
   match shape{
    ValueShape::I64|ValueShape::U64=>Ok(Layout{
     size:8,align:8,tag_offset:None,payload_offset:None
    }),
    ValueShape::Bool=>Ok(Layout{
     size:1,align:1,tag_offset:None,payload_offset:None
    }),
    ValueShape::Option(value)=>{
     tagged(&[inner(value,depth+1)?])
    }
    ValueShape::Result(ok,error)=>{
     tagged(&[inner(ok,depth+1)?,inner(error,depth+1)?])
    }
   }
  }
  fn tagged(payloads:&[Layout])->Result<Layout>{
   let align=payloads.iter().map(|p|p.align).max().unwrap_or(1);
   let payload_size=payloads.iter().map(|p|p.size).max().unwrap_or(0);
   let payload_offset=round_up(1,align)?;
   let end=payload_offset.checked_add(payload_size)
    .ok_or(LayoutError("sum value layout overflow".into()))?;
   let size=round_up(end,align)?;
   if size>MAX_VALUE_SIZE{return bad("sum value exceeds 4096 byte limit");}
   Ok(Layout{
    size,align,tag_offset:Some(0),payload_offset:Some(payload_offset)
   })
  }
  inner(self,0)
 }
 /// Resolve the exact payload shape and offset of one variant.
 /// None is deliberately payload-less even if its Option storage
 /// reserves inactive bytes to preserve a uniform fixed layout.
 pub fn variant_slot(&self,variant:SumVariant)->Result<VariantSlot<'_>>{
  let tag=self.tag_of(variant)?;
  let child=match (self,variant){
   (Self::Option(_),SumVariant::None)=>None,
   (Self::Option(value),SumVariant::Some)=>Some(value.as_ref()),
   (Self::Result(ok,_),SumVariant::Ok)=>Some(ok.as_ref()),
   (Self::Result(_,err),SumVariant::Err)=>Some(err.as_ref()),
   _=>return bad("variant does not belong to sum type"),
  };
  Ok(VariantSlot{
   tag,payload:child,
   payload_offset:if child.is_some(){self.layout()?.payload_offset}else{None},
  })
 }
 /// Canonical, collision-free TEXT descriptor for this compiler-owned
 /// layout profile. Do not treat the version string as an established
 /// cross-image, cross-platform or C ABI contract.
 pub fn descriptor(&self)->Result<String>{
  fn name(shape:&ValueShape)->String{
   match shape{
    ValueShape::I64=>"i64".into(),
    ValueShape::U64=>"u64".into(),
    ValueShape::Bool=>"bool".into(),
    ValueShape::Option(value)=>format!("Option<{}>",name(value)),
    ValueShape::Result(ok,error)=>format!("Result<{},{}>",name(ok),name(error)),
   }
  }
  let layout=self.layout()?;
  Ok(format!(
   "UCELL-INLINE-LE-v1:{}:size={}:align={}",
   name(self),layout.size,layout.align
  ))
 }
 /// Explicit LLVM allocation STORAGE type for this inline layout
 /// on targets where i64 has 8-byte ABI alignment. It deliberately
 /// uses byte-oriented or i64-array union payload storage, NOT an
 /// LLVM variant payload value or an executable lowering recipe.
 /// Any actual load/extract must still prove the variant tag.
 pub fn llvm_storage_type(&self)->Result<String>{
  let layout=self.layout()?;
  match self{
   Self::I64|Self::U64=>Ok("i64".into()),
   Self::Bool=>Ok("i8".into()),
   Self::Option(_)|Self::Result(_,_)=>{
    let offset=layout.payload_offset
     .ok_or(LayoutError("missing aggregate payload offset".into()))?;
    let payload_bytes=layout.size.checked_sub(offset)
     .ok_or(LayoutError("invalid aggregate offset".into()))?;
    match layout.align{
     8 if payload_bytes%8==0=>Ok(format!(
      "{{ i8, [{} x i64] }}",payload_bytes/8
     )),
     1=>Ok(format!("{{ i8, [{} x i8] }}",payload_bytes)),
     _=>bad("unsupported LLVM inline aggregate alignment"),
    }
   }
  }
 }
 pub fn tag_of(&self,variant:SumVariant)->Result<u8>{
  match (self,variant){
   (Self::Option(_),SumVariant::None)=>Ok(0),
   (Self::Option(_),SumVariant::Some)=>Ok(1),
   (Self::Result(_,_),SumVariant::Ok)=>Ok(0),
   (Self::Result(_,_),SumVariant::Err)=>Ok(1),
   _=>bad("variant does not belong to sum type"),
  }
 }
 /// Decode ONLY valid discriminant values. A malformed tag is not a
 /// default None/Err and must not read inactive payload bytes.
 pub fn variant_for_tag(&self,tag:u8)->Result<SumVariant>{
  match (self,tag){
   (Self::Option(_),0)=>Ok(SumVariant::None),
   (Self::Option(_),1)=>Ok(SumVariant::Some),
   (Self::Result(_,_),0)=>Ok(SumVariant::Ok),
   (Self::Result(_,_),1)=>Ok(SumVariant::Err),
   _=>bad("invalid sum discriminator"),
  }
 }
}
impl ValueShape{
 /// Pair the exact type-layout identity with canonical bytes. A caller
 /// transferring these values across CodeImages must compare the
 /// descriptor BEFORE decoding: distinct ADT shapes can share the
 /// same size and even the same byte sequence (e.g. zero-filled tags).
 pub fn encode_with_descriptor(
  &self,value:&Value
 )->Result<(String,Vec<u8>)>{
  Ok((self.descriptor()?,self.encode(value)?))
 }
 /// Refuse stale or incompatible shape metadata before observing tags
 /// or payloads. This is structural type identity, not authentication.
 pub fn decode_with_descriptor(
  &self,descriptor:&str,bytes:&[u8]
 )->Result<Value>{
  if descriptor!=self.descriptor()?{
   return bad("inline value type/layout descriptor mismatch");
  }
  self.decode(bytes)
 }
 /// Canonical little-endian inline bytes, with explicit tag bytes
 /// and zeroed inactive payload and alignment padding. The shape
 /// must match the value at every level.
 pub fn encode(&self,value:&Value)->Result<Vec<u8>>{
  let layout=self.layout()?;
  let mut bytes=vec![0u8;layout.size];
  fn fill(shape:&ValueShape,value:&Value,bytes:&mut [u8])->Result<()>{
   match (shape,value){
    (ValueShape::I64,Value::I64(n))=>bytes.copy_from_slice(&n.to_le_bytes()),
    (ValueShape::U64,Value::U64(n))=>bytes.copy_from_slice(&n.to_le_bytes()),
    (ValueShape::Bool,Value::Bool(v))=>bytes[0]=u8::from(*v),
    (ValueShape::Option(_),Value::None)=>bytes[0]=0,
    (ValueShape::Option(child),Value::Some(value))=>{
     bytes[0]=1;
     place(shape,child,value,bytes)?;
    }
    (ValueShape::Result(ok,_),Value::Ok(value))=>{
     bytes[0]=0;
     place(shape,ok,value,bytes)?;
    }
    (ValueShape::Result(_,err),Value::Err(value))=>{
     bytes[0]=1;
     place(shape,err,value,bytes)?;
    }
    _=>return bad("value does not match the declared sum shape"),
   }
   Ok(())
  }
  fn place(
   parent:&ValueShape,child:&ValueShape,value:&Value,bytes:&mut [u8]
  )->Result<()>{
   let offset=parent.layout()?.payload_offset
    .ok_or(LayoutError("sum has no payload offset".into()))?;
   let encoded=child.encode(value)?;
   let end=offset.checked_add(encoded.len())
    .ok_or(LayoutError("sum payload offset overflow".into()))?;
   let target=bytes.get_mut(offset..end)
    .ok_or(LayoutError("payload exceeds sum layout".into()))?;
   target.copy_from_slice(&encoded);
   Ok(())
  }
  fill(self,value,&mut bytes)?;
  Ok(bytes)
 }

 /// Decode only exact, canonical inline bytes of the declared
 /// type. Inactive payloads, unused variant storage and padding
 /// must all be zero; bools must be exactly 0 or 1.
 pub fn decode(&self,bytes:&[u8])->Result<Value>{
  let layout=self.layout()?;
  if bytes.len()!=layout.size{
   return bad("incorrect inline value byte length");
  }
  fn payload(
   parent:&ValueShape,child:&ValueShape,bytes:&[u8]
  )->Result<Value>{
   let offset=parent.layout()?.payload_offset
    .ok_or(LayoutError("sum has no payload offset".into()))?;
   let size=child.layout()?.size;
   let end=offset.checked_add(size)
    .ok_or(LayoutError("sum payload offset overflow".into()))?;
   let slice=bytes.get(offset..end)
    .ok_or(LayoutError("payload exceeds sum layout".into()))?;
   child.decode(slice)
  }
  let decoded=match self{
   ValueShape::I64=>{
    let array:[u8;8]=bytes.try_into()
     .map_err(|_|LayoutError("invalid i64 width".into()))?;
    Value::I64(i64::from_le_bytes(array))
   }
   ValueShape::U64=>{
    let array:[u8;8]=bytes.try_into()
     .map_err(|_|LayoutError("invalid u64 width".into()))?;
    Value::U64(u64::from_le_bytes(array))
   }
   ValueShape::Bool=>match bytes[0]{
    0=>Value::Bool(false),1=>Value::Bool(true),
    _=>return bad("invalid bool discriminant"),
   },
   ValueShape::Option(child)=>match bytes[0]{
    0=>Value::None,
    1=>Value::Some(Box::new(payload(self,child,bytes)?)),
    _=>return bad("invalid Option discriminator"),
   },
   ValueShape::Result(ok,err)=>match bytes[0]{
    0=>Value::Ok(Box::new(payload(self,ok,bytes)?)),
    1=>Value::Err(Box::new(payload(self,err,bytes)?)),
    _=>return bad("invalid Result discriminator"),
   },
  };
  if self.encode(&decoded)?.as_slice()!=bytes{
   return bad("noncanonical sum payload or alignment padding");
  }
  Ok(decoded)
 }
}
/// Apply one .cer pattern to validated inline data. A successful
/// Some/Ok/Err binding retains the *child* shape, not the outer sum
/// shape, so a subsequent match can inspect a nested tag safely.
/// This prepares typed match lowering; it is not a dynamic SSA branch.
pub fn match_inline_pattern(
 shape:&ValueShape,bytes:&[u8],pattern:&Pattern
)->Result<PatternDecision>{
 let value=shape.decode(bytes)?;
 match pattern{
  Pattern::Wildcard=>Ok(PatternDecision::Matched(None)),
  Pattern::Bool(expected)=>{
   let ValueShape::Bool=shape else{return bad("boolean pattern on non-bool");};
   Ok(if value==Value::Bool(*expected){
    PatternDecision::Matched(None)
   }else{PatternDecision::NoMatch})
  }
  Pattern::Integer(expected)=>{
   if matches!(shape,ValueShape::U64)&&*expected<0{
    return bad("negative integer pattern is invalid for u64");
   }
   let matches=match (shape,&value){
    (ValueShape::I64,Value::I64(actual))=>actual==expected,
    (ValueShape::U64,Value::U64(actual)) if *expected>=0=>
     *actual==*expected as u64,
    (ValueShape::I64|ValueShape::U64,_)=>false,
    _=>return bad("integer pattern on non-integer value"),
   };
   Ok(if matches{PatternDecision::Matched(None)}
    else{PatternDecision::NoMatch})
  }
  Pattern::UnsignedInteger(expected)=>{
   let (ValueShape::U64,Value::U64(actual))=(shape,&value) else{
    return bad("wide unsigned pattern requires u64");
   };
   Ok(if actual==expected{PatternDecision::Matched(None)}
    else{PatternDecision::NoMatch})
  }
  Pattern::Variant{name,binding}=>{
   let variant=match name.as_str(){
    "Some"=>SumVariant::Some,"None"=>SumVariant::None,
    "Ok"=>SumVariant::Ok,"Err"=>SumVariant::Err,
    _=>return bad("unrecognized sum pattern variant"),
   };
   let slot=shape.variant_slot(variant)?;
   if binding.is_some()&&slot.payload.is_none(){
    return bad("cannot bind a payload-less sum variant");
   }
   let active=match (&value,variant){
    (Value::Some(value),SumVariant::Some)|
    (Value::Ok(value),SumVariant::Ok)|
    (Value::Err(value),SumVariant::Err)=>Some(value.as_ref()),
    (Value::None,SumVariant::None)=>None,
    _=>return Ok(PatternDecision::NoMatch),
   };
   let bound=match (binding,slot.payload,active){
    (None,_,_)=>None,
    (Some(name),Some(shape),Some(value))=>Some(TypedBinding{
     name:name.clone(),shape:shape.clone(),value:value.clone()
    }),
    _=>return bad("cannot bind a payload-less sum variant"),
   };
   Ok(PatternDecision::Matched(bound))
  }
 }
}
/// Lower a constant .cer expression into the exact canonical inline
/// bytes of its declared type. Only literal scalars and nested ADT
/// constructors are accepted: variables, arbitrary calls, operators and
/// runtime-dependent expressions must go through executable MIR.
pub fn constant_expr(ty:&Type,expr:&Expr)->Result<(String,Vec<u8>)>{
 let shape=ValueShape::parse(ty)?;
 fn value(shape:&ValueShape,expr:&Expr)->Result<Value>{
  if let Expr::Group(inner)=expr{return value(shape,inner);}
  match (shape,expr){
   (ValueShape::I64,Expr::Integer(n))=>Ok(Value::I64(*n)),
   (ValueShape::I64,Expr::Unary{operator,operand}) if operator=="-"=> {
    let Expr::Integer(n)=operand.as_ref() else{
     return bad("signed constant requires an integer literal");
    };
    let negated=n.checked_neg().ok_or_else(||
     LayoutError("signed integer constant overflow".into())
    )?;
    Ok(Value::I64(negated))
   }
   (ValueShape::U64,Expr::UnsignedInteger(n))=>Ok(Value::U64(*n)),
   (ValueShape::U64,Expr::Integer(n)) if *n>=0=>Ok(Value::U64(*n as u64)),
   (ValueShape::Bool,Expr::Boolean(n))=>Ok(Value::Bool(*n)),
   // A nullary Option needs no argument list: `None` and `None()`
   // denote the same constant in every position that expects Option.
   (ValueShape::Option(_),Expr::Variable(name)) if name=="None"=>Ok(Value::None),
   (ValueShape::Option(child),Expr::Call{callee,arguments})=>{
    let Expr::Variable(name)=callee.as_ref() else{
     return bad("Option constant constructor must use a direct name");
    };
    match (name.as_str(),arguments.as_slice()){
     ("None",[])=>Ok(Value::None),
     ("Some",[payload])=>Ok(Value::Some(Box::new(value(child,payload)?))),
     _=>bad("invalid Option constructor or payload count"),
    }
   }
   (ValueShape::Result(ok,err),Expr::Call{callee,arguments})=>{
    let Expr::Variable(name)=callee.as_ref() else{
     return bad("Result constant constructor must use a direct name");
    };
    match (name.as_str(),arguments.as_slice()){
     ("Ok",[payload])=>Ok(Value::Ok(Box::new(value(ok,payload)?))),
     ("Err",[payload])=>Ok(Value::Err(Box::new(value(err,payload)?))),
     _=>bad("invalid Result constructor or payload count"),
    }
   }
   _=>bad("expression is not a constant of the declared value shape"),
  }
 }
 let typed=value(&shape,expr)?;
 shape.encode_with_descriptor(&typed)
}
#[cfg(test)]
mod tests{
 use super::*;
 fn ty(name:&str,args:Vec<Type>)->Type{
  Type{name:name.into(),arguments:args}
 }
 #[test]
 fn sum_layout_keeps_explicit_tag_and_full_integer_payload_bits(){
  let option=ValueShape::parse(&ty("Option",vec![ty("i64",vec![])])).unwrap();
  assert_eq!(option.layout().unwrap(),Layout{
   size:16,align:8,tag_offset:Some(0),payload_offset:Some(8)
  });
  let small=ValueShape::parse(&ty("Option",vec![ty("bool",vec![])])).unwrap();
  assert_eq!(small.layout().unwrap(),Layout{
   size:2,align:1,tag_offset:Some(0),payload_offset:Some(1)
  });
  let result=ValueShape::parse(&ty("Result",vec![
   ty("u64",vec![]),ty("bool",vec![])
  ])).unwrap();
  assert_eq!(result.layout().unwrap().size,16);
  assert_eq!(result.tag_of(SumVariant::Err),Ok(1));
  assert_eq!(result.variant_for_tag(0),Ok(SumVariant::Ok));
  assert!(result.variant_for_tag(2).is_err());
  assert!(small.tag_of(SumVariant::Err).is_err());
 }
 #[test]
 fn parsed_nested_match_arms_preserve_binding_type_through_two_levels(){
  use ucellc_parser::{parse,Item,Statement};
  let source=r#"
   fn choose(v:Option<Result<u64,bool>>)->u64{
    match v{
     Some(inner)=>{
      match inner{
       Ok(number)=>{return number;},
       Err(reason)=>{return 0;}
      }
     },
     None=>{return 0;}
    }
   }
  "#;
  let parsed=parse(source).unwrap();
  let Item::Function(f)=&parsed.items[0] else{panic!("function");};
  let Statement::Match{arms,..}=&f.body[0] else{panic!("outer match");};
  let shape=ValueShape::Option(Box::new(ValueShape::Result(
   Box::new(ValueShape::U64),Box::new(ValueShape::Bool)
  )));
  let bytes=shape.encode(&Value::Some(Box::new(
   Value::Ok(Box::new(Value::U64(u64::MAX)))
  ))).unwrap();
  let matched=match_inline_pattern(&shape,&bytes,&arms[0].pattern).unwrap();
  let PatternDecision::Matched(Some(inner))=matched else{
   panic!("outer arm should bind typed inner sum");
  };
  assert_eq!(inner.name,"inner");
  let Statement::Match{arms:inner_arms,..}=&arms[0].body[0] else{
   panic!("nested match");
  };
  let inner_bytes=inner.shape.encode(&inner.value).unwrap();
  let second=match_inline_pattern(&inner.shape,&inner_bytes,
   &inner_arms[0].pattern).unwrap();
  let PatternDecision::Matched(Some(number))=second else{
   panic!("inner arm should bind the u64 value");
  };
  assert_eq!(number.name,"number");
  assert_eq!(number.shape,ValueShape::U64);
  assert_eq!(number.value,Value::U64(u64::MAX));
 }
 #[test]
 fn nested_sum_pattern_bindings_carry_exact_child_shape(){
  let shape=ValueShape::Option(Box::new(ValueShape::Result(
   Box::new(ValueShape::U64),Box::new(ValueShape::Bool)
  )));
  let source=Value::Some(Box::new(Value::Err(Box::new(Value::Bool(true)))));
  let bytes=shape.encode(&source).unwrap();
  let outer=match_inline_pattern(&shape,&bytes,&Pattern::Variant{
   name:"Some".into(),binding:Some("inner".into())
  }).unwrap();
  let PatternDecision::Matched(Some(inner))=outer else{
   panic!("expected a typed Some payload");
  };
  assert_eq!(inner.name,"inner");
  assert_eq!(inner.shape,ValueShape::Result(
   Box::new(ValueShape::U64),Box::new(ValueShape::Bool)
  ));
  assert_eq!(inner.value,Value::Err(Box::new(Value::Bool(true))));
  let nested=inner.shape.encode(&inner.value).unwrap();
  let result=match_inline_pattern(&inner.shape,&nested,&Pattern::Variant{
   name:"Err".into(),binding:Some("reason".into())
  }).unwrap();
  let PatternDecision::Matched(Some(reason))=result else{
   panic!("expected the nested Err payload");
  };
  assert_eq!(reason.name,"reason");
  assert_eq!(reason.shape,ValueShape::Bool);
  assert_eq!(reason.value,Value::Bool(true));
  assert_eq!(match_inline_pattern(&shape,&bytes,&Pattern::Variant{
   name:"None".into(),binding:None
  }).unwrap(),PatternDecision::NoMatch);
  assert_eq!(match_inline_pattern(&shape,&bytes,&Pattern::Wildcard).unwrap(),
   PatternDecision::Matched(None));
 }
 #[test]
 fn nested_pattern_reader_rejects_invalid_tag_family_or_payload_binding(){
  let shape=ValueShape::Option(Box::new(ValueShape::U64));
  let bytes=shape.encode(&Value::None).unwrap();
  assert!(match_inline_pattern(&shape,&bytes,&Pattern::Variant{
   name:"Err".into(),binding:None
  }).is_err());
  assert!(match_inline_pattern(&shape,&bytes,&Pattern::Variant{
   name:"None".into(),binding:Some("invalid".into())
  }).is_err());
  let mut invalid_tag=bytes.clone();
  invalid_tag[0]=3;
  assert!(match_inline_pattern(&shape,&invalid_tag,&Pattern::Wildcard).is_err());
  let unsigned=ValueShape::U64;
  let val=unsigned.encode(&Value::U64(7)).unwrap();
  assert!(match_inline_pattern(&unsigned,&val,&Pattern::Integer(-1)).is_err());
  assert_eq!(match_inline_pattern(&unsigned,&val,&Pattern::Integer(7)).unwrap(),
   PatternDecision::Matched(None));
  assert_eq!(match_inline_pattern(&unsigned,&val,&Pattern::UnsignedInteger(8))
   .unwrap(),PatternDecision::NoMatch);
 }
 #[test]
 fn nested_cer_constructor_is_lowered_into_canonical_typed_bytes(){
  use ucellc_parser::{parse,Item,Statement};
  let source=
   "fn main()->Option<Result<u64,bool>>{ \
     return Some(Ok(18446744073709551615));}";
  let parsed=parse(source).unwrap();
  let Item::Function(f)=&parsed.items[0] else{panic!("expected function");};
  let Statement::Return(Some(expr))=&f.body[0] else{
   panic!("expected return expression");
  };
  let ty=f.output.as_ref().unwrap();
  let (descriptor,bytes)=constant_expr(ty,expr).unwrap();
  let shape=ValueShape::parse(ty).unwrap();
  assert_eq!(descriptor,shape.descriptor().unwrap());
  assert_eq!(shape.decode_with_descriptor(&descriptor,&bytes).unwrap(),
   Value::Some(Box::new(Value::Ok(Box::new(Value::U64(u64::MAX))))));
  assert_eq!(bytes[0],1);
  assert_eq!(bytes[8],0);
  assert_eq!(&bytes[16..24],&u64::MAX.to_le_bytes());
 }
 #[test]
 fn nested_cer_constant_type_mismatches_and_dynamic_values_are_rejected(){
  use ucellc_parser::{parse,Item,Statement};
  let cases=[
   ("Option<Result<u64,bool>>","Some(Ok(false))"),
   ("Option<Result<u64,bool>>","Some(Some(7))"),
   ("Result<u64,Option<bool>>","Err(Some(3))"),
   ("Option<i64>","Some(unknown)"),
   ("Option<i64>","Some(1+2)"),
   ("Option<i64>","Some(1,2)"),
   ("Option<Result<u64,bool>>","Ok(7)"),
   ("u64","-1"),
   ("bool","1"),
  ];
  for (ty,value) in cases{
   let source=format!("fn main()->{ty}{{return {value};}}");
   let parsed=parse(&source).unwrap();
   let Item::Function(f)=&parsed.items[0] else{panic!("function");};
   let Statement::Return(Some(expr))=&f.body[0] else{
    panic!("return expression");
   };
   assert!(constant_expr(f.output.as_ref().unwrap(),expr).is_err(),
    "{source}");
  }
 }
 #[test]
 fn signed_minimum_and_nested_none_constants_preserve_exact_shape(){
  use ucellc_parser::{parse,Item,Statement};
  for (ty,expression,expected) in [
   ("i64","-9223372036854775808",Value::I64(i64::MIN)),
   ("Option<Result<u64,bool>>","None()",Value::None),
   ("Option<Result<u64,bool>>","Some(Err(true))",
    Value::Some(Box::new(Value::Err(Box::new(Value::Bool(true)))))),
   ("Result<u64,Option<bool>>","Err(None())",
    Value::Err(Box::new(Value::None))),
  ]{
   let parsed=parse(&format!("fn main()->{ty}{{return {expression};}}")).unwrap();
   let Item::Function(f)=&parsed.items[0] else{panic!("function");};
   let Statement::Return(Some(expr))=&f.body[0] else{
    panic!("return expression");
   };
   let ty=f.output.as_ref().unwrap();
   let (_,bytes)=constant_expr(ty,expr).unwrap();
   assert_eq!(ValueShape::parse(ty).unwrap().decode(&bytes).unwrap(),expected);
  }
 }
 #[test]
 fn nested_result_option_roundtrip_preserves_all_tags_and_scalar_bits(){
  let shape=ValueShape::parse(&ty("Option",vec![
   ty("Result",vec![
    ty("u64",vec![]),
    ty("Option",vec![ty("bool",vec![])]),
   ])
  ])).unwrap();
  let layout=shape.layout().unwrap();
  assert_eq!(layout.align,8);
  assert_eq!(layout.size,24);
  assert_eq!(layout.payload_offset,Some(8));
  let values=[
   Value::None,
   Value::Some(Box::new(Value::Ok(Box::new(Value::U64(u64::MAX))))),
   Value::Some(Box::new(Value::Err(Box::new(Value::None)))),
   Value::Some(Box::new(Value::Err(Box::new(
    Value::Some(Box::new(Value::Bool(true)))
   )))),
  ];
  let bytes=values.iter().map(|value|{
   let encoded=shape.encode(value).unwrap();
   assert_eq!(encoded.len(),layout.size);
   assert_eq!(shape.decode(&encoded).unwrap(),*value);
   encoded
  }).collect::<Vec<_>>();
  assert!(bytes.windows(2).all(|pair|pair[0]!=pair[1]));
  assert_eq!(bytes[0],vec![0u8;24]);
  assert_eq!(bytes[1][0],1); // Some
  assert_eq!(bytes[1][8],0); // Result::Ok
  assert_eq!(&bytes[1][16..24],&u64::MAX.to_le_bytes());
  assert_eq!(bytes[2][8],1); // Result::Err
  assert_eq!(bytes[2][16],0); // inner None
  assert_eq!(bytes[3][16],1); // inner Some
  assert_eq!(bytes[3][17],1); // true
 }
 #[test]
 fn encoded_nested_values_reject_wrong_variant_and_inactive_padding(){
  let shape=ValueShape::parse(&ty("Result",vec![
   ty("Option",vec![ty("u64",vec![])]),
   ty("bool",vec![])
  ])).unwrap();
  for wrong in [
   Value::None,
   Value::Some(Box::new(Value::U64(1))),
   Value::Err(Box::new(Value::U64(1))),
   Value::Ok(Box::new(Value::Bool(false))),
   Value::Ok(Box::new(Value::Some(Box::new(Value::Bool(true))))),
  ]{
   assert!(shape.encode(&wrong).is_err(),"{wrong:?}");
  }
  let good=shape.encode(&Value::Err(Box::new(Value::Bool(true)))).unwrap();
  assert_eq!(shape.decode(&good).unwrap(),
   Value::Err(Box::new(Value::Bool(true))));
  let mut wrong_tag=good.clone();
  wrong_tag[0]=2;
  assert!(shape.decode(&wrong_tag).is_err());
  let mut inactive=good.clone();
  inactive[10]=42;
  assert!(shape.decode(&inactive).is_err());
  let mut bad_bool=good.clone();
  bad_bool[8]=3;
  assert!(shape.decode(&bad_bool).is_err());
  assert!(shape.decode(&good[..good.len()-1]).is_err());
  assert!(shape.decode(&[0;1]).is_err());
  let mut nested=shape.encode(&Value::Ok(Box::new(
   Value::Some(Box::new(Value::U64(7)))
  ))).unwrap();
  nested[8]=5;
  assert!(shape.decode(&nested).is_err());
 }
 #[test]
 fn nested_variant_slots_and_abi_descriptors_are_exact(){
  let inner=ValueShape::Option(Box::new(ValueShape::U64));
  let shape=ValueShape::Result(
   Box::new(inner.clone()),Box::new(ValueShape::Bool)
  );
  let ok=shape.variant_slot(SumVariant::Ok).unwrap();
  let err=shape.variant_slot(SumVariant::Err).unwrap();
  assert_eq!(ok.tag,0);
  assert_eq!(err.tag,1);
  assert_eq!(ok.payload,Some(&inner));
  assert_eq!(ok.payload_offset,Some(8));
  assert_eq!(err.payload,Some(&ValueShape::Bool));
  assert_eq!(err.payload_offset,Some(8));
  assert!(shape.variant_slot(SumVariant::Some).is_err());
  let no=inner.variant_slot(SumVariant::None).unwrap();
  assert_eq!(no.tag,0);
  assert!(no.payload.is_none());
  assert_eq!(no.payload_offset,None);
  assert_eq!(inner.variant_slot(SumVariant::Some).unwrap().payload_offset,Some(8));
  let d=shape.descriptor().unwrap();
  assert_eq!(d,"UCELL-INLINE-LE-v1:Result<Option<u64>,bool>:size=24:align=8");
  assert_ne!(d,ValueShape::Result(Box::new(ValueShape::Bool),
    Box::new(inner)).descriptor().unwrap());
  assert_ne!(ValueShape::Option(Box::new(ValueShape::I64))
    .descriptor().unwrap(),ValueShape::Option(Box::new(ValueShape::U64))
    .descriptor().unwrap());
  assert_eq!(shape.llvm_storage_type().unwrap(),"{ i8, [2 x i64] }");
  assert_eq!(ValueShape::Option(Box::new(ValueShape::Bool))
    .llvm_storage_type().unwrap(),"{ i8, [1 x i8] }");
  assert_eq!(ValueShape::I64.llvm_storage_type().unwrap(),"i64");
 }
 #[test]
 fn descriptor_prevents_cross_version_same_bytes_type_confusion(){
  let old=ValueShape::Option(Box::new(ValueShape::U64));
  let changed=ValueShape::Result(
   Box::new(ValueShape::U64),Box::new(ValueShape::Bool)
  );
  // Both have 16-byte layouts, and zero bytes are structurally
  // ambiguous without an explicit versioned type identity.
  assert_eq!(old.layout().unwrap(),changed.layout().unwrap());
  let (descriptor,bytes)=old.encode_with_descriptor(&Value::None).unwrap();
  assert_eq!(changed.decode(&bytes).unwrap(),
   Value::Ok(Box::new(Value::U64(0))));
  assert!(changed.decode_with_descriptor(&descriptor,&bytes).is_err());
  assert_eq!(old.decode_with_descriptor(&descriptor,&bytes).unwrap(),
   Value::None);
  let (new_descriptor,new_bytes)=changed.encode_with_descriptor(
   &Value::Ok(Box::new(Value::U64(0)))
  ).unwrap();
  assert_ne!(descriptor,new_descriptor);
  assert_eq!(bytes,new_bytes);
 }
 #[test]
 fn scalar_codec_is_lossless_and_rejects_noncanonical_bool(){
  for (shape,value) in [
   (ValueShape::I64,Value::I64(i64::MIN)),
   (ValueShape::I64,Value::I64(i64::MAX)),
   (ValueShape::U64,Value::U64(u64::MAX)),
   (ValueShape::U64,Value::U64(0)),
   (ValueShape::Bool,Value::Bool(false)),
   (ValueShape::Bool,Value::Bool(true)),
  ]{
   assert_eq!(shape.decode(&shape.encode(&value).unwrap()).unwrap(),value);
  }
  assert!(ValueShape::Bool.decode(&[2]).is_err());
  assert!(ValueShape::U64.encode(&Value::I64(-1)).is_err());
  assert!(ValueShape::I64.encode(&Value::U64(u64::MAX)).is_err());
 }
 #[test]
 fn invalid_arity_and_excessive_depth_are_not_valid_sum_abi(){
  assert!(ValueShape::parse(&ty("Option",vec![])).is_err());
  let mut nested=ty("bool",vec![]);
  for _ in 0..17{nested=ty("Option",vec![nested]);}
  assert!(ValueShape::parse(&nested).is_err());
 }
}

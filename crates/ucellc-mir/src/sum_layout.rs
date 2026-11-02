//! Provisional inline tagged Option/Result value-layout planner.
//!
//! This is a compiler-side ABI DESCRIPTION ONLY, not yet native
//! Option/Result executable lowering. No sentinel value can
//! represent None/Err: the discriminator is an explicit independent
//! byte and both scalar payloads keep their full bit width.
//!
//! Nested generic sums are bounded to avoid arithmetic overflow
//! or unbounded layouts from adversarial source code.
use ucellc_parser::Type;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum SumVariant{None,Some,Ok,Err}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum ValueShape{
 I64,U64,Bool,
 Option(Box<ValueShape>),
 Result(Box<ValueShape>,Box<ValueShape>),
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
 fn invalid_arity_and_excessive_depth_are_not_valid_sum_abi(){
  assert!(ValueShape::parse(&ty("Option",vec![])).is_err());
  let mut nested=ty("bool",vec![]);
  for _ in 0..17{nested=ty("Option",vec![nested]);}
  assert!(ValueShape::parse(&nested).is_err());
 }
}

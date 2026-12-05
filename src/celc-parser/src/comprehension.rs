//! Structural traversal for collection syntax. Typed clients manage the
//! lexical scopes of generators themselves; this helper only maps syntax.
use crate::{ComprehensionOutput,Expr,Qualifier};

pub fn children(expr:&Expr)->Vec<&Expr>{
 let mut out=Vec::new();
 match expr{
  Expr::MapLiteral(entries)=>for (key,value) in entries{out.push(key);out.push(value);},
  Expr::BinaryLiteral(values)=>out.extend(values),
  Expr::Comprehension{output,qualifiers}=>{
   match output{
    ComprehensionOutput::List(value)=>out.push(value.as_ref()),
    ComprehensionOutput::Map{key,value}=>{out.push(key.as_ref());out.push(value.as_ref());},
    ComprehensionOutput::Binary(values)=>out.extend(values),
   }
   for qualifier in qualifiers{
    out.push(match qualifier{
     Qualifier::Generate{iterable,..}|Qualifier::MapGenerate{iterable,..}|
     Qualifier::BinaryGenerate{iterable,..}=>iterable,
     Qualifier::Filter(condition)=>condition,
    });
   }
  }
  _=>{},
 }
 out
}

pub fn map_children<E>(expr:&Expr,map:&mut impl FnMut(&Expr)->Result<Expr,E>)->Option<Result<Expr,E>>{
 if !matches!(expr,Expr::MapLiteral(..)|Expr::BinaryLiteral(..)|Expr::Comprehension{..}){return None;}
 Some((||Ok(match expr{
  Expr::MapLiteral(entries)=>Expr::MapLiteral(entries.iter().map(|(key,value)|
   Ok((map(key)?,map(value)?))).collect::<Result<Vec<_>,E>>()?),
  Expr::BinaryLiteral(values)=>Expr::BinaryLiteral(values.iter().map(&mut *map).collect::<Result<Vec<_>,E>>()?),
  Expr::Comprehension{output,qualifiers}=>Expr::Comprehension{
   output:match output{
    ComprehensionOutput::List(value)=>ComprehensionOutput::List(Box::new(map(value)?)),
    ComprehensionOutput::Map{key,value}=>ComprehensionOutput::Map{key:Box::new(map(key)?),value:Box::new(map(value)?)},
    ComprehensionOutput::Binary(values)=>ComprehensionOutput::Binary(values.iter().map(&mut *map).collect::<Result<Vec<_>,E>>()?),
   },
   qualifiers:qualifiers.iter().map(|qualifier|Ok(match qualifier{
    Qualifier::Generate{name,iterable}=>Qualifier::Generate{name:name.clone(),iterable:map(iterable)?},
    Qualifier::MapGenerate{key,value,iterable}=>Qualifier::MapGenerate{key:key.clone(),value:value.clone(),iterable:map(iterable)?},
    Qualifier::BinaryGenerate{name,iterable}=>Qualifier::BinaryGenerate{name:name.clone(),iterable:map(iterable)?},
    Qualifier::Filter(condition)=>Qualifier::Filter(map(condition)?),
   })).collect::<Result<Vec<_>,E>>()?,
  },
  _=>unreachable!(),
 }))())
}

/// Demand placed on an expression by its surrounding context (LC-02 / LC-03).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultDemand {
    Value,
    Discard,
    LenOnly,
    Fold,
}

/// Whether a comprehension in `ResultDemand::Discard` position can safely omit
/// its output container allocation without losing runtime validation traps.
/// Binary comprehensions keep their accumulator so out-of-range byte checks
/// (`0..=255`) remain observable (AUD-29).
pub fn can_discard_comprehension(output: &ComprehensionOutput) -> bool {
    matches!(output, ComprehensionOutput::List(_) | ComprehensionOutput::Map { .. })
}

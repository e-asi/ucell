//! Embedding example; compile with `cargo check -p ucell-eval --example resident_service`.
//! This source has not been run as part of the feature-development batch.
use ucell_eval::resident::{Config,Plan};

fn main()->Result<(),String>{
 let source=include_str!("../../../examples/resident-service/main.cer");
 let plan=Plan::compile(source,"Counter",Config::default()).map_err(|errors|format!("{errors:?}"))?;
 let mut session=plan.start().map_err(|errors|format!("{errors:?}"))?;
 for request in ["Add(5)","Get()","Delayed(2)","Identity()","Quit()"]{
  let execution=session.request(request).map_err(|errors|format!("{errors:?}"))?;
  if let Some(error)=execution.outcome.error{return Err(error.to_string());}
  println!("{request}: {:?}",execution.outcome.reply);
 }
 session.shutdown();Ok(())
}

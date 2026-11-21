//! Compile-only embedding source for monitor/link and supervised children.
use ucell_eval::resident::{Config,Plan};
fn main()->Result<(),String>{
 let source=include_str!("../../../examples/actor-lifecycle/supervisor.cer");
 let plan=Plan::compile(source,"Gateway",Config::default()).map_err(|errors|format!("{errors:?}"))?;
 let mut session=plan.start().map_err(|errors|format!("{errors:?}"))?;
 for request in ["Create(\"transient\")","Add(0,5)","Crash(0)","Add(0,2)","Remove(0)"]{
  let execution=session.request(request).map_err(|errors|format!("{errors:?}"))?;
  if let Some(error)=execution.outcome.error{return Err(error.to_string());}
  println!("{request}: {:?}",execution.outcome.reply);
 }
 println!("lifecycle: {:?}",session.lifecycle_stats());session.shutdown();Ok(())
}

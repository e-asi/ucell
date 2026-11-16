//! Group supervision API example. This feature batch only compiles it.
use ucell_eval::resident::{Config,Plan};
fn main()->Result<(),String>{
 let source=include_str!("../../../examples/actor-lifecycle/groups.cer");
 let plan=Plan::compile(source,"Fleet",Config::default()).map_err(|errors|format!("{errors:?}"))?;
 let mut session=plan.start().map_err(|errors|format!("{errors:?}"))?;
 for request in ["Configure(\"rest_for_one\",16)","Create(\"permanent\")","Create(\"transient\")",
  "Add(0,5)","Add(1,7)","Crash(1)","Read(0)","Read(1)","Info()","Terminate(1)","Status(1)","Restart(1)","Remove(1)","Remove(0)"]{
  let execution=session.request(request).map_err(|errors|format!("{errors:?}"))?;
  if let Some(error)=execution.outcome.error{return Err(error.to_string());}
  println!("{request}: {:?}",execution.outcome.reply);
 }
 println!("lifecycle: {:?}",session.lifecycle_stats());session.shutdown();Ok(())
}

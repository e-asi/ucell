use std::time::{Instant,Duration};
use ucell_eval::resident::{Plan,Config};
use ucellc_mir::sum_layout::Value;
fn main(){
 assert!(cfg!(feature="actor-profile"),"enable actor-profile");
 let source="actor Counter { state { @id(1) total:u64=0 } on @id(1) Add(value:u64)->u64 { state.total+=value;return state.total; } }";
 let mut session=Plan::compile(source,"Counter",Config::default()).unwrap().start().unwrap();
 for _ in 0..1000{session.request_values(1,vec![Value::U64(1)],Instant::now()+Duration::from_secs(10)).unwrap();}
 ucell_nested_vm::perf::reset();let start=Instant::now();let count=20000;
 for _ in 0..count{let result=session.request_values(1,vec![Value::U64(1)],Instant::now()+Duration::from_secs(10)).unwrap();assert!(result.outcome.error.is_none());}
 println!("{{\"case\":\"profile_total\",\"count\":{count},\"mean_us\":{:.4}}}",start.elapsed().as_secs_f64()*1e6/count as f64);
 for sample in ucell_nested_vm::perf::snapshot(){println!("{{\"case\":\"{}\",\"count\":{},\"total_ns\":{},\"mean_us\":{:.4}}}",sample.name,sample.count,sample.nanoseconds,sample.nanoseconds as f64/sample.count.max(1)as f64/1000.0);}
}

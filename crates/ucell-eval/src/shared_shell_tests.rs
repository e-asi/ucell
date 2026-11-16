use super::*;
use ucellc_mir::sum_layout::Value as V;
fn submit(s:&mut shell::Session,source:&str)->Execution{let result=s.submit(source).unwrap_or_else(|e|panic!("{source}\n{e:?}"));assert_eq!(result.outcome.error,None,"{source}");result}
#[test]
fn shared_shell_counter_survives_submissions_and_last_alias_is_collected(){
    let mut s=shell::Session::new(shell::Config::default()).unwrap();
    submit(&mut s,"let resource:Result<Shared<u64>,String>=shared_new(0);");
    assert_eq!(s.shared_stats().live,1);
    submit(&mut s,"let add=fn[resource:Result<Shared<u64>,String>=clone(resource)](n:u64)->Result<u64,String>{return shared_add(resource?,n);};");
    submit(&mut s,"let read=fn[resource:Result<Shared<u64>,String>=clone(resource)]()->Result<u64,String>{return shared_get(resource?);};");
    assert_eq!(submit(&mut s,"add(2)").outcome.reply,Some(V::Ok(Box::new(V::U64(2)))));
    assert!(s.drop_binding("resource"));
    assert_eq!(submit(&mut s,"add(3)").outcome.reply,Some(V::Ok(Box::new(V::U64(5)))));
    assert!(s.drop_binding("add"));assert_eq!(s.shared_stats().live,1);
    assert_eq!(submit(&mut s,"read()").outcome.reply,Some(V::Ok(Box::new(V::U64(5)))));
    assert!(s.drop_binding("read"));
    assert_eq!(s.shared_stats().live,0);assert_eq!(s.shared_stats().pending,0);assert_eq!(s.shared_stats().collected,1);
}
#[test]
fn shared_shell_close_snapshots_nested_resources_and_reset(){
    let mut s=shell::Session::new(shell::Config::default()).unwrap();
    submit(&mut s,"fn make()->Result<Shared<String>,String>{return shared_new(\"before\");}fn read(cell:Result<Shared<String>,String>)->Result<String,String>{return shared_get(cell?);}fn swap(cell:Result<Shared<String>,String>)->Result<String,String>{return shared_swap(cell?,\"after\");}fn close(cell:Result<Shared<String>,String>)->Result<bool,String>{shared_close(cell?);return Ok(true);}");
    submit(&mut s,"let cell:Result<Shared<String>,String>=make();let snapshot:Result<String,String>=read(clone(cell));");
    assert_eq!(submit(&mut s,"swap(clone(cell))").outcome.reply,Some(V::Ok(Box::new(V::Text("before".into())))));
    assert_eq!(submit(&mut s,"snapshot").outcome.reply,Some(V::Ok(Box::new(V::Text("before".into())))));
    assert_eq!(submit(&mut s,"read(clone(cell))").outcome.reply,Some(V::Ok(Box::new(V::Text("after".into())))));
    submit(&mut s,"close(clone(cell))");assert_eq!(s.shared_stats().live,0);
    assert!(matches!(submit(&mut s,"read(clone(cell))").outcome.reply,Some(V::Err(_))));
    submit(&mut s,"let second:Result<Shared<String>,String>=make();");assert_eq!(s.shared_stats().live,1);
    s.reset();assert_eq!(s.shared_stats().live,0);assert!(s.bindings().is_empty());
}
#[test]
fn shared_shell_failure_collects_new_cells_but_keeps_committed_cell_writes(){
    let mut s=shell::Session::new(shell::Config::default()).unwrap();
    submit(&mut s,"let resource:Result<Shared<u64>,String>=shared_new(0);let add=fn[resource:Result<Shared<u64>,String>=clone(resource)](n:u64)->Result<u64,String>{return shared_add(resource?,n);};");
    let failure=s.submit("let orphan:Result<Shared<u64>,String>=shared_new(10);add(2);assert(false);").unwrap();
    assert!(failure.outcome.error.is_some());assert_eq!(s.shared_stats().live,1);assert_eq!(s.shared_stats().collected,1);assert_eq!(s.shared_stats().pending,0);
    assert!(!s.bindings().iter().any(|(name,_)|*name=="orphan"));
    assert_eq!(submit(&mut s,"add(3)").outcome.reply,Some(V::Ok(Box::new(V::U64(5)))));
    // A displayed temporary is not a session root.
    submit(&mut s,"shared_new(20)");assert_eq!(s.shared_stats().live,1);assert_eq!(s.shared_stats().collected,2);
    // A newly created cell can escape through a write into an old root even
    // when the snippet subsequently fails. It must remain reachable.
    let mut s=shell::Session::new(shell::Config::default()).unwrap();
    submit(&mut s,"fn install(outer:Result<Shared<Option<Shared<u64>>>,String>)->Result<bool,String>{let inner:Shared<u64>=shared_new(51)?;return shared_set(outer?,Some(inner));}fn peek(outer:Result<Shared<Option<Shared<u64>>>,String>)->Result<u64,String>{match shared_get(outer?)?{Some(inner)=>{return shared_get(inner);},None=>{return Err(\"empty\");}}}");
    submit(&mut s,"let outer:Result<Shared<Option<Shared<u64>>>,String>=shared_new(None);");
    assert!(s.submit("install(clone(outer));assert(false);").unwrap().outcome.error.is_some());
    assert_eq!(s.shared_stats().live,2);assert_eq!(submit(&mut s,"peek(clone(outer))").outcome.reply,Some(V::Ok(Box::new(V::U64(51)))));
    assert!(s.drop_binding("outer"));assert_eq!(s.shared_stats().live,0);
}
#[test]
fn shared_shell_cells_trace_other_cells_and_keep_callable_payload_code(){
    let mut s=shell::Session::new(shell::Config::default()).unwrap();
    submit(&mut s,"fn wrap(cell:Result<Shared<u64>,String>)->Result<Shared<Shared<u64>>,String>{return shared_new(cell?);}fn peek(cell:Result<Shared<Shared<u64>>,String>)->Result<u64,String>{return shared_get(shared_get(cell?)?);}");
    submit(&mut s,"let inner:Result<Shared<u64>,String>=shared_new(7);let outer:Result<Shared<Shared<u64>>,String>=wrap(clone(inner));");
    assert_eq!(s.shared_stats().live,2);assert!(s.drop_binding("inner"));assert_eq!(s.shared_stats().live,2);
    assert_eq!(submit(&mut s,"peek(clone(outer))").outcome.reply,Some(V::Ok(Box::new(V::U64(7)))));
    assert!(s.drop_binding("outer"));assert_eq!(s.shared_stats().live,0);
    submit(&mut s,"let callback:Fn<u64,u64>=fn(n:u64)->u64{std::time::sleep_ms(0);return n+9;};let holder:Result<Shared<Fn<u64,u64>>,String>=shared_new(clone(callback));");
    assert!(s.drop_binding("callback"));assert_eq!(s.shared_stats().live,1);
    submit(&mut s,"fn invoke(holder:Result<Shared<Fn<u64,u64>>,String>,n:u64)->Result<u64,String>{let f:Fn<u64,u64>=shared_get(holder?)?;return Ok(f(n));}");
    assert_eq!(submit(&mut s,"invoke(clone(holder),3)").outcome.reply,Some(V::Ok(Box::new(V::U64(12)))));
    assert!(s.drop_binding("holder"));assert_eq!(s.shared_stats().live,0);
}
#[test]
fn shared_shell_check_only_does_not_create_runtime_resources(){
    let mut s=shell::Session::new(shell::Config{check_only:true,..Default::default()}).unwrap();
    submit(&mut s,"let cell:Result<Shared<u64>,String>=shared_new(0);");
    submit(&mut s,"let callback=fn[cell:Result<Shared<u64>,String>=clone(cell)](n:u64)->Result<u64,String>{return shared_add(cell?,n);};");
    submit(&mut s,"callback(2)");assert_eq!(s.shared_stats().created,0);assert_eq!(s.shared_stats().live,0);
}
#[test]
fn shared_shell_deadline_cancellation_and_fuel_failure_leave_no_orphan(){
    use std::{sync::{Arc,atomic::{AtomicBool,Ordering}},time::Duration};
    let mut s=shell::Session::new(shell::Config{request_timeout:Duration::from_millis(80),..Default::default()}).unwrap();
    let r=s.submit("let orphan:Result<Shared<u64>,String>=shared_new(4);std::time::sleep_ms(1000);").unwrap();
    assert_eq!(r.outcome.error,Some(ucell_nested_vm::eval::Error::DeadlineExceeded));
    assert_eq!(s.shared_stats().created,1);assert_eq!(s.shared_stats().live,0);assert_eq!(s.shared_stats().pending,0);assert!(s.bindings().is_empty());
    let cancel=Arc::new(AtomicBool::new(false));
    let mut s=shell::Session::new(shell::Config{options:Options{cancel:Some(cancel.clone()),..Default::default()},..Default::default()}).unwrap();
    let trigger=cancel.clone();let thread=std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(700));trigger.store(true,Ordering::Release);});
    let r=s.submit("let orphan:Result<Shared<u64>,String>=shared_new(4);std::time::sleep_ms(5000);").unwrap();thread.join().unwrap();
    assert_eq!(r.outcome.error,Some(ucell_nested_vm::eval::Error::Cancelled));assert_eq!(s.shared_stats().created,1);assert_eq!(s.shared_stats().live,0);assert_eq!(s.shared_stats().pending,0);
    cancel.store(false,Ordering::Release);submit(&mut s,"let kept:Result<Shared<u64>,String>=shared_new(9);");assert_eq!(s.shared_stats().live,1);
    let mut s=shell::Session::new(shell::Config{options:Options{fuel:5000,..Default::default()},..Default::default()}).unwrap();
    let r=s.submit("let orphan:Result<Shared<u64>,String>=shared_new(4);let n:u64=0;while true{n+=1;}").unwrap();
    assert_eq!(r.outcome.error,Some(ucell_nested_vm::eval::Error::FuelExceeded));assert_eq!(s.shared_stats().created,1);assert_eq!(s.shared_stats().live,0);
}
#[test]
fn shared_shell_redefinition_rejects_live_payload_schema_changes(){
    let mut s=shell::Session::new(shell::Config::default()).unwrap();
    submit(&mut s,"struct Payload{value:u64}fn make()->Result<Shared<Payload>,String>{return shared_new(Payload{value:5});}fn read(c:Result<Shared<Payload>,String>)->Result<u64,String>{let p:Payload=shared_get(c?)?;return Ok(p.value);}");
    submit(&mut s,"let kept:Result<Shared<Payload>,String>=make();");
    let rejected=s.submit("struct Payload{value:String}fn make()->Result<Shared<Payload>,String>{return shared_new(Payload{value:\"changed\"});}fn read(c:Result<Shared<Payload>,String>)->Result<u64,String>{let p:Payload=shared_get(c?)?;return Ok(len(p.value));}").err().expect("live schema change must fail");
    assert!(rejected.iter().any(|d|d.code=="E_SHELL_TYPE_CHANGE"),"{rejected:?}");
    assert_eq!(submit(&mut s,"read(clone(kept))").outcome.reply,Some(V::Ok(Box::new(V::U64(5)))));
}
#[test]
fn shared_shell_capacity_failure_retires_cells_and_allows_later_submission(){
    let mut s=shell::Session::new(shell::Config::default()).unwrap();
    let r=s.submit("let i:u64=0;while i<70{shared_new(i);i+=1;}").unwrap();
    assert!(r.outcome.error.is_some());assert_eq!(s.shared_stats().created,64);assert_eq!(s.shared_stats().live,0);assert_eq!(s.shared_stats().collected,64);assert_eq!(s.shared_stats().pending,0);
    submit(&mut s,"let kept:Result<Shared<u64>,String>=shared_new(8);");assert_eq!(s.shared_stats().live,1);
    submit(&mut s,"fn recycle()->Result<bool,String>{let i:u64=0;while i<70{let c:Shared<u64>=shared_new(i)?;shared_close(c);i+=1;}return Ok(true);}");
    assert_eq!(submit(&mut s,"recycle()").outcome.reply,Some(V::Ok(Box::new(V::Bool(true)))));
    assert_eq!(s.shared_stats().live,1);assert_eq!(s.shared_stats().created,135);assert_eq!(s.shared_stats().collected,134);
}
#[test]
fn shared_shell_module_reload_preserves_cell_and_captured_identity(){
    let stamp=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let root=std::env::temp_dir().join(format!("ucell-shared-module-{}-{stamp}",std::process::id()));
    std::fs::create_dir_all(root.join("app")).unwrap();let file=root.join("app/counter.cer");
    let source=|delta|format!("module app.counter;pub fn make()->Result<Shared<u64>,String>{{return shared_new(10);}}pub fn add(cell:Result<Shared<u64>,String>,n:u64)->Result<u64,String>{{return shared_add(cell?,n+{delta});}}");
    std::fs::write(&file,source(0)).unwrap();
    let mut s=shell::Session::new(shell::Config{module_root:root.clone(),..Default::default()}).unwrap();
    s.load_module("app.counter").unwrap();
    submit(&mut s,"let cell:Result<Shared<u64>,String>=make();let callback:Fn<u64,Result<u64,String>>=fn_ref(add,clone(cell));");
    assert_eq!(submit(&mut s,"callback(2)").outcome.reply,Some(V::Ok(Box::new(V::U64(12)))));
    std::fs::write(&file,source(1)).unwrap();s.reload_modules().unwrap();
    assert_eq!(submit(&mut s,"callback(2)").outcome.reply,Some(V::Ok(Box::new(V::U64(15)))));assert_eq!(s.shared_stats().created,1);
    assert!(s.drop_binding("cell"));assert_eq!(s.shared_stats().live,1);assert!(s.drop_binding("callback"));assert_eq!(s.shared_stats().live,0);
    drop(s);std::fs::remove_dir_all(root).unwrap();
}

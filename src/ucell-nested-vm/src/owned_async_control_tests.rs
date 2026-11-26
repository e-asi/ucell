//! Targeted regression coverage for async control flow and prepared execution.
use super::*;
fn frame(source:&str,parameters:&[Value],options:Options)->Frame{
    let ast=ucellc_parser::parse(source).unwrap();
    let program=Arc::new(ucellc_async_mir::owned::lower_program(&ast,"entry").unwrap());
    Frame::with_program(Arc::new(CodeImage::new(1,[0;32],1,())),program,parameters,options).unwrap()
}
#[test]
fn async_match_generic_payloads_and_loop_transfers_follow_selected_arms(){
 let source=r#"enum Event{Data(String),Empty}
 async fn echo<T>(value:T)->T{await std::time::sleep_ms(0);return value;}
 async fn entry()->i64{
  event=await echo(Event::Data("kept"));count=0;total=0;
  case event of Event::Data(text) -> begin saved_text=await echo(text);print(saved_text); end; Event::Empty -> begin await std::time::sleep_ms(0); end end
  while count<4{count+=1;case count of 1 -> begin await std::time::sleep_ms(0);continue; end; 3 -> begin await std::time::sleep_ms(0);break; end; _ -> begin total+=await echo(count); end end}
  result:Result<Vec<i64>,String>=Ok(vec_from([2,3]));
  case await echo(result) of Ok(values) -> begin saved=await echo(values);if len(saved)==2 -> begin return total+2; end end return -2; end; Err(message) -> begin print(message);return -1; end end
 }"#;
 let mut frame=frame(source,&[],Options::default());let(result,waits)=drive(&mut frame);
 assert_eq!(result,Poll::Complete(Some(Value::I64(4))));assert_eq!(waits,7);assert_eq!(frame.take_output(),b"kept");
}
#[test]
fn async_expression_owned_reads_mutation_targets_and_unsigned_context_survive_waits(){
 let source=r#"async fn text()->String{await std::time::sleep_ms(0);return "same";}
 async fn number()->u64{await std::time::sleep_ms(0);return 3;}
 fn sum(a:u64,b:u64)->u64{return a+b;}
 async fn entry()->u64{
  value="same";first:u64=1;values:Vec<u64>=vec_from([first]);
  if value==await text() -> begin print(value); end end
  vec_push(values,await number());
  return sum(1,await number())+len(values);
 }"#;
 let mut frame=frame(source,&[],Options::default());assert_eq!(drive(&mut frame),(Poll::Complete(Some(Value::U64(6))),3));assert_eq!(frame.take_output(),b"same");
}
#[test]
fn async_expression_arithmetic_arguments_and_compound_assignments_preserve_order(){
 let source=r#"
 fn mark(label:String,value:i64)->i64{print(label);return value;}
 fn pair(a:i64,b:i64)->i64{return a*10+b;}
 async fn number(label:String,value:i64)->i64{print(label);await std::time::sleep_ms(0);return value;}
 async fn entry()->i64{
  value=mark("a",2)+await number("b",3)*await number("c",4);
  value+=await number("d",1);
  nested=await number("g",pair(mark("e",1),await number("f",2)));
  if await number("h",value)>10 andalso pair(await number("i",1),2)==12 -> begin
   return value+nested+pair(mark("j",2),await number("k",3));
   end end return 0;
 }"#;
 let mut frame=frame(source,&[],Options::default());
 let(result,waits)=drive(&mut frame);
 assert_eq!(result,Poll::Complete(Some(Value::I64(50))));assert_eq!(waits,8);
 assert_eq!(frame.take_output(),b"abcdefghijk");
 let mut failed=super::control_tests::frame(r#"fn explode(value:i64)->i64{return 10/value;}
 fn pair(a:i64,b:i64)->i64{return a+b;} async fn number()->i64{print("unexpected");await std::time::sleep_ms(0);return 1;}
 async fn entry()->i64{return pair(explode(0),await number());}"#,&[],Options::default());
 let(result,waits)=drive(&mut failed);assert!(matches!(result,Poll::Failed(_)));assert_eq!(waits,0);assert!(failed.take_output().is_empty());
}
#[test]
fn async_composition_preserves_short_circuit_order_and_loop_rechecks(){
 let source=r#"
 async fn flag(label:String,value:bool)->bool{print(label);await std::time::sleep_ms(0);return value;}
 async fn entry()->bool{
  accepted=false andalso await flag("skip1",true);
  accepted=await flag("a",true) andalso not await flag("b",false);
  if accepted orelse await flag("skip2",false) -> begin  end end
  count=0;while count<2 andalso await flag("c",true){count+=1;continue;}
  return await flag("d",false) orelse await flag("e",true);
 }"#;
 for slice in [1,32]{
  let mut execution=frame(source,&[],Options::default());let mut waits=0;
  let result=loop{match execution.poll(slice){
   Poll::Yielded=>{},Poll::Awaiting(ticket)=>{execution.take_request().unwrap();waits+=1;execution.resume(ticket,None).unwrap();},
   result=>break result,
  }};
  assert_eq!(result,Poll::Complete(Some(Value::Bool(true))));assert_eq!(waits,6);assert_eq!(execution.take_output(),b"abccde");
 }
}
#[test]
fn awaited_inputs_repeat_conditions_and_evaluate_iterables_once(){
 let source=r#"
 async fn ready(value:i64)->bool{print_i64(value);await std::time::sleep_ms(0);return value<3;}
 async fn values()->Vec<i64>{print("load");await std::time::sleep_ms(0);return vec_from([1,2,3]);}
 async fn entry()->i64{
  count=0;total=0;
  while await ready(count){count+=1;if count==2 -> begin continue; end end total+=count;}
  if await ready(0) -> begin total+=10; end; _ -> begin total=100; end end
  for value in await values(){total+=value;}
  return total;
 }"#;
 for slice in [1,32]{
  let mut execution=frame(source,&[],Options::default());let mut waits=0;
  let result=loop{match execution.poll(slice){
   Poll::Yielded=>{},Poll::Awaiting(ticket)=>{let request=execution.take_request().unwrap();assert_eq!(request.callee,"std::time::sleep_ms");waits+=1;execution.resume(ticket,None).unwrap();},
   result=>break result,
  }};
  assert_eq!(result,Poll::Complete(Some(Value::I64(20))));assert_eq!(waits,6);assert_eq!(execution.take_output(),b"01230load");
 }
}
#[test]
fn awaited_inputs_execute_empty_bodies_and_preserve_cancellation(){
 let source="async fn check()->bool{print(\"check\");await std::time::sleep_ms(0);return false;} async fn values()->Vec<i64>{print(\"load\");return vec_from([1,2]);} async fn entry(){if (await check()) -> begin  end end while (await check()){}for _ in await values(){}}";
 let mut execution=frame(source,&[],Options::default());assert_eq!(drive(&mut execution),(Poll::Complete(None),2));assert_eq!(execution.take_output(),b"checkcheckload");
 let flag=Arc::new(AtomicBool::new(false));
 let mut execution=frame(source,&[],Options{cancel:Some(Arc::clone(&flag)),..Default::default()});
 let ticket=loop{match execution.poll(32){Poll::Yielded=>{},Poll::Awaiting(ticket)=>break ticket,other=>panic!("{other:?}")}};
 execution.take_request().unwrap();flag.store(true,Ordering::Release);assert!(execution.resume(ticket,None).is_err());
}
#[test]
fn borrowed_projection_keeps_aggregate_sources_and_copy_outputs_independent(){
 let source="struct Item{values:[i64;3],label:String} async fn entry(item:Item)->i64{saved:[i64;3]=item.values;item.values[1]+=10;if item.label!=\"same\" -> begin return 0; end end return saved[1]+item.values[1]+item.values[0];}";
 let argument=Value::Record(vec![Value::Array(vec![Value::I64(1),Value::I64(2),Value::I64(3)]),Value::Text("same".into())]);
 for slice in [1,64]{
  let mut execution=frame(source,std::slice::from_ref(&argument),Options::default());
  let result=loop{match execution.poll(slice){Poll::Yielded=>{},done=>break done}};
  assert_eq!(result,Poll::Complete(Some(Value::I64(15))));
 }
 assert_eq!(argument,Value::Record(vec![Value::Array(vec![Value::I64(1),Value::I64(2),Value::I64(3)]),Value::Text("same".into())]));
}
#[test]
fn slice_pin_tracks_recursive_helpers_and_segment_changes(){
 let source="fn sum(value:i64)->i64{if value==0 -> begin return 0; end end return value+sum(value-1);} async fn child(value:i64)->i64{return sum(value);} async fn entry(value:i64)->i64{first:i64=await child(value);return sum(first);}";
 let mut expected=None;
 for slice in [1,2,17,64,16384]{
  let mut execution=frame(source,&[Value::I64(3)],Options::default());
  let outcome=loop{match execution.poll(slice){Poll::Yielded=>{},terminal=>break terminal}};
  assert_eq!(outcome,Poll::Complete(Some(Value::I64(21))));
  let stats=execution.statistics();let cost=(stats.steps,stats.fuel_used,stats.max_depth,stats.peak_memory_bytes);
  if let Some(expected)=expected{assert_eq!(cost,expected);}else{expected=Some(cost);}
 }
}
#[test]
fn parallel_phi_rotations_survive_small_and_large_merge_sets(){
 for count in [2,6]{
  let names=(0..count).map(|index|format!("x{index}")).collect::<Vec<_>>();
  let declarations=names.iter().enumerate().map(|(index,name)|format!("{name}:i64={};",index+1)).collect::<String>();
  let assignments=(0..count-1).map(|index|format!("{}={};",names[index],names[index+1])).collect::<String>();
  let result=names.iter().enumerate().map(|(index,name)|format!("{name}*{}",10i64.pow(index as u32))).collect::<Vec<_>>().join("+");
  let source=format!("async fn entry()->i64{{{declarations}i:i64=0;while i<3{{saved:i64=x0;{assignments}{}=saved;i+=1;}}return {result};}}",names.last().unwrap());
  let mut values=(1..=count as i64).collect::<Vec<_>>();values.rotate_left(3%count);
  let expected=values.iter().enumerate().map(|(index,value)|value*10i64.pow(index as u32)).sum();
  let mut execution=frame(&source,&[],Options::default());
  assert_eq!(drive(&mut execution),(Poll::Complete(Some(Value::I64(expected))),0));
 }
}
#[test]
fn prepared_program_matches_checked_calls_and_await_boundaries(){
 let source="fn bump(value:i64)->i64{return value+1;} async fn child(value:i64)->i64{await std::time::sleep_ms(0);return bump(value);} async fn entry(value:i64)->i64{result:i64=await child(value);return bump(result);}";
 let ast=ucellc_parser::parse(source).unwrap();
 let program=Arc::new(ucellc_async_mir::owned::lower_program(&ast,"entry").unwrap());
 let executable=Executable::prepare(Arc::clone(&program)).unwrap();
 let image=Arc::new(CodeImage::new(9,[4;32],1,()));
 for input in [0,10,100]{
  let mut checked=Frame::with_program(Arc::clone(&image),Arc::clone(&program),&[Value::I64(input)],Options::default()).unwrap();
  let mut cached=Frame::with_executable(Arc::clone(&image),Arc::clone(&executable),&[Value::I64(input)],Options::default()).unwrap();
  assert_eq!(drive(&mut checked),drive(&mut cached));
  assert_eq!(cached.statistics().fuel_used,checked.statistics().fuel_used);
  assert_eq!(cached.statistics().peak_memory_bytes,checked.statistics().peak_memory_bytes);
  assert_eq!(cached.code_image().version,9);
 }
}
#[test]
fn prepared_program_retains_per_invocation_controls_and_values(){
 let ast=ucellc_parser::parse("async fn entry(value:i64)->i64{return value+1;}").unwrap();
 let executable=Executable::prepare(Arc::new(ucellc_async_mir::owned::lower_program(&ast,"entry").unwrap())).unwrap();
 let image=Arc::new(CodeImage::new(1,[0;32],1,()));
 let make=|values:&[Value],options|Frame::with_executable(Arc::clone(&image),Arc::clone(&executable),values,options);
 assert!(matches!(make(&[Value::Bool(true)],Options::default()),Err(Error::ReplyType(_))));
 assert!(matches!(make(&[Value::I64(1)],Options{fuel:0,..Options::default()}),Err(Error::FuelExceeded)));
 assert!(matches!(make(&[Value::I64(1)],Options{max_memory_bytes:1,..Options::default()}),Err(Error::MemoryExceeded)));
 assert!(matches!(make(&[Value::I64(1)],Options{deadline:Some(Instant::now()),..Options::default()}),Err(Error::DeadlineExceeded)));
 let flag=Arc::new(AtomicBool::new(false));
 let mut cancelled=make(&[Value::I64(1)],Options{cancel:Some(Arc::clone(&flag)),..Options::default()}).unwrap();
 flag.store(true,Ordering::Release);assert_eq!(cancelled.poll(32),Poll::Failed(Error::Cancelled));
 let mut healthy=make(&[Value::I64(9)],Options::default()).unwrap();
 assert_eq!(drive(&mut healthy),(Poll::Complete(Some(Value::I64(10))),0));
}
fn drive(frame:&mut Frame)->(Poll,usize){
    let mut waits=0;
    for _ in 0..10_000{
        match frame.poll(32){
            Poll::Yielded=>{},
            Poll::Awaiting(ticket)=>{
                let request=frame.take_request().unwrap();assert_eq!(request.callee,"std::time::sleep_ms");assert_eq!(request.ticket,ticket);
                waits+=1;frame.resume(ticket,None).unwrap();
            },
            terminal=>return (terminal,waits),
        }
    }
    panic!("async graph did not terminate within test bound")
}
#[test]
fn branch_loop_and_early_return_follow_exact_edges(){
    let mut frame=frame("async fn entry(value:i64)->i64{if value<0 -> begin return value; end end while value<4{value+=1;if value==2 -> begin continue; end end await std::time::sleep_ms(0);if value==3 -> begin break; end end }return value;}",&[Value::I64(0)],Options::default());
    let (result,waits)=drive(&mut frame);
    assert_eq!(result,Poll::Complete(Some(Value::I64(3))));assert_eq!(waits,2);
    assert_eq!(frame.stats.max_depth,1);
}
#[test]
fn loop_wait_generations_reject_previous_ticket(){
    let mut frame=frame("async fn entry(value:i64)->i64{while value<2{await std::time::sleep_ms(0);value+=1;}return value;}",&[Value::I64(0)],Options::default());
    fn waiting(frame:&mut Frame)->AwaitRequest{
        for _ in 0..100{match frame.poll(32){Poll::Yielded=>{},Poll::Awaiting(_)=>return frame.take_request().unwrap(),other=>panic!("expected wait, got {other:?}")}}
        panic!("missing wait")
    }
    let first=waiting(&mut frame);frame.resume(first.ticket,None).unwrap();let second=waiting(&mut frame);
    assert_ne!(first.ticket,second.ticket);assert_eq!(frame.resume(first.ticket,None),Err(Error::StaleTicket));
    frame.resume(second.ticket,None).unwrap();assert_eq!(drive(&mut frame).0,Poll::Complete(Some(Value::I64(2))));
}

#[test]
fn resumable_nif_uses_the_declared_native_symbol_after_await(){
 let source="fn __ucell_nif__fast_math__add(a:i64,b:i64)->i64{return -91;} async fn entry()->i64{await std::time::sleep_ms(0);return __ucell_nif__fast_math__add(12,30);}";
 let root=std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
 let dir=root.join("target/resumable-nif-tests").join(std::process::id().to_string());
 std::fs::create_dir_all(&dir).unwrap();
 let library=dir.join(format!("{}fast_math{}",std::env::consts::DLL_PREFIX,std::env::consts::DLL_SUFFIX));
 let output=std::process::Command::new(std::env::var_os("RUSTC").unwrap_or_else(||"rustc".into()))
  .args(["--edition=2021","--crate-type=cdylib","--crate-name=fast_math"]).arg(root.join("examples/rust-nif/native/fast_math/src/lib.rs"))
  .arg("-o").arg(&library).output().unwrap();
 assert!(output.status.success(),"{}",String::from_utf8_lossy(&output.stderr));
 crate::nif::register_library("fast_math",&library).unwrap();
 let mut run=frame(source,&[],Options::default());
 assert_eq!(drive(&mut run),(Poll::Complete(Some(Value::I64(42))),1));
 assert_eq!(run.statistics().backend,"cranelift-jit");
 let mut text=frame(r#"fn __ucell_nif__fast_math__reverse_str(input:String)->String{return "";} async fn entry()->String{await std::time::sleep_ms(0);return __ucell_nif__fast_math__reverse_str("abc");}"#,&[],Options::default());
 assert_eq!(drive(&mut text),(Poll::Complete(Some(Value::Text("cba".into()))),1));
 let mut wrong_type=frame("fn __ucell_nif__fast_math__add(a:i64,b:i64)->bool{return false;} async fn entry()->bool{return __ucell_nif__fast_math__add(1,2);}",&[],Options::default());
 assert!(matches!(drive(&mut wrong_type),(Poll::Failed(Error::Machine(Fault::InvalidValue(_))),0)));
 let mut missing=frame(&source.replace("fast_math","missing_fast_math"),&[],Options::default());
 assert!(matches!(drive(&mut missing),(Poll::Failed(Error::Machine(Fault::InvalidPlan(reason))),1) if reason.contains("not loaded")));
 // Each NIF call site has its own ABI. The final call must reach the real
 // library with argc=1, even after a successful argc=2 call to the same symbol.
 let ordinary=ucellc_parser::parse(r#"fn entry()->i64 {
  sum:i64=nif_call("fast_math","add",20,22);print_i64(sum);
  text:String=nif_call("fast_math","reverse_str","cba");print(text);
  bad:i64=nif_call("fast_math","add",20);return bad;
 }"#).unwrap();
 let program=crate::eval::Program::new(ucellc_mir::nested::lower(&ordinary).unwrap()).unwrap();
 let outcome=program.run("entry",&[],crate::eval::Options::default());
 assert_eq!(outcome.stats.backend,"cranelift-jit");
 assert_eq!(outcome.output,b"42abc");
 assert!(matches!(outcome.error,Some(crate::eval::Error::InvalidPlan(reason)) if reason.contains("expects 2 i64 args")));
}

#[test]
fn an_ordinary_call_after_await_keeps_its_guest_fuel_across_slices() {
 let helper="fn sum(n:u64)->u64 {if n==0 -> begin return 0; end end return n+sum(n-1);}";
 let src=format!("{helper} async fn entry(n:u64)->u64 {{ a=sum(n); await std::time::sleep_ms(0); return a+sum(n); }}");
 let exe=Executable::prepare(Arc::new(ucellc_async_mir::owned::lower_program(&ucellc_parser::parse(&src).unwrap(),"entry").unwrap())).unwrap();
 let ordinary=crate::eval::Program::new(ucellc_mir::nested::lower(&ucellc_parser::parse(helper).unwrap()).unwrap()).unwrap();
 let native=|n|ordinary.run("sum",&[Value::U64(n)],Default::default()).stats.fuel_used;
 let run=|n,slice,fuel|{
  let ledger=Arc::new(SharedBudget::new(fuel,64));
  let mut f=Frame::with_executable(Arc::new(CodeImage::new(1,[0;32],1,())),exe.clone(),&[Value::U64(n)],
      Options{fuel,shared:Some(ledger.clone()),..Default::default()}).unwrap();
  let mut awaits=0;
  let mut yields=0;
  let result=loop{match f.poll(slice){
   Poll::Yielded=>yields+=1,
   Poll::Awaiting(ticket)=>{f.take_request().unwrap();f.resume(ticket,None).unwrap();awaits+=1;},
   end=>break end,
  }};
  assert_eq!(ledger.fuel_used(),f.statistics().fuel_used);
  (result,ledger.fuel_used(),awaits,yields)
 };
 let overhead=run(0,1,100_000).1;
 let expected=overhead+2*(native(64)-native(0));
 for slice in [1,16,64] {
  let (result,used,awaits,yields)=run(64,slice,expected);
  assert_eq!(result,Poll::Complete(Some(Value::U64(4160))));
  assert_eq!((used,awaits),(expected,1));
  assert!(yields>0);
  assert_eq!(run(64,slice,expected-1).0,Poll::Failed(Error::FuelExceeded));
 }
}

#[test]
fn cooperative_word_loops_match_single_step_costs_and_precise_faults(){
 let source="async fn entry(n:u64,seed:u64)->u64{i:u64=0;total:u64=seed;while i<n{total+=i;i+=1;}return total;}";
 let ast=ucellc_parser::parse(source).unwrap();
 let exe=Executable::prepare(Arc::new(ucellc_async_mir::owned::lower_program(&ast,"entry").unwrap())).unwrap();
 let image=Arc::new(CodeImage::new(1,[0;32],1,()));
 for (seed,fuel) in [(3,1_000_000),(u64::MAX-6,1_000_000),(3,180)]{
  let run=|slice,shared:bool|{
   let shared=shared.then(||Arc::new(SharedBudget::new(fuel,64)));
   let mut f=Frame::with_executable(image.clone(),exe.clone(),&[Value::U64(70),Value::U64(seed)],
    Options{fuel,shared:shared.clone(),..Default::default()}).unwrap();
   let end=if slice==0{
    // Execute only the general compiled body as the reference. The optimized
    // loop supports mid-block resume, so even poll(1) can use word registers.
    f.stats.backend="cranelift-jit";
    let body=f.machine.as_mut().unwrap().take_jit_body().unwrap().1;
    loop{
     let mut host=FrameHost{frame:&mut f,error:None};let mut one=1;
     match body.run(&mut host,&mut one){
      Ok(crate::resumable_jit::Stop::Complete(done))=>break f.complete_segment(done.reply).unwrap(),
      Ok(crate::resumable_jit::Stop::Yielded|crate::resumable_jit::Stop::Switched)=>{},
      Err(error)=>break Poll::Failed(host.error.unwrap_or(Error::Machine(error))),
     }
    }
   }else{loop{match f.poll(slice){Poll::Yielded=>continue,done=>break done}}};
   let stats=f.statistics();assert_eq!(stats.backend,"cranelift-jit");
   if let Some(shared)=shared{assert_eq!(shared.fuel_used(),stats.fuel_used);}
   (end,stats.steps,stats.fuel_used,stats.peak_memory_bytes)
  };
  let reference=run(0,false);
  if seed==3&&fuel>180{assert_eq!(reference.0,Poll::Complete(Some(Value::U64(2418))));}
  for slice in [1,4,16,256,16384]{for shared in [false,true]{assert_eq!(run(slice,shared),reference);}}
 }
}

#[test]
fn scalar_batches_match_the_single_step_jit_at_every_yield() {
    let source = "async fn entry(n:u64,seed:u64)->u64 {
        i:u64=0; acc:u64=seed; while i<n {
          if i%2==0 -> begin acc+=i; end; _ -> begin acc+=2; end end
          i+=1;
        } return acc; }";
    check_scalar_yields(source, 25, &[(1, 1_000_000), (u64::MAX-25, 1_000_000), (1, 301)],
        &[1, 2, 3, 7, 16, 31, 256]);
}

#[test]
fn funded_nested_loops_preserve_each_resume_and_fault_prefix() {
    // Two headers, unequal branch lengths, and both forward and backward Phis.
    // The late overflow and the low-fuel case exercise different side exits.
    let source = "async fn entry(n:u64,seed:u64)->u64 {
        i:u64=0; acc:u64=seed; while i<n {
            j:u64=0; while j<4 {
                if j%2==0 -> begin acc+=1; end; _ -> begin acc+=j*2; end end
                j+=1;
            }
            i+=1;
        } return acc; }";
    check_scalar_yields(source, 40, &[(7, 1_000_000), (u64::MAX-175, 1_000_000), (1, 1800)],
        &[7, 31, 32, 63, 256, 257, 16_384]);
}

fn check_scalar_yields(source: &str, n: u64, cases: &[(u64,u64)], slices: &[u32]) {
    let ast = ucellc_parser::parse(source).unwrap();
    let exe = Executable::prepare(Arc::new(ucellc_async_mir::owned::lower_program(&ast, "entry").unwrap())).unwrap();
    let image = Arc::new(CodeImage::new(1, [0;32], 1, ()));
    for &(seed, fuel) in cases {
        for &slice in slices {
            let new_frame = || Frame::with_executable(image.clone(), exe.clone(), &[Value::U64(n), Value::U64(seed)],
                Options { fuel, cancel: Some(Arc::new(AtomicBool::new(false))), ..Default::default() }).unwrap();
            let mut fast = new_frame();
            let mut reference = new_frame();
            let body = reference.machine.as_mut().unwrap().take_jit_body().unwrap().1;
            assert!(body.scalar.is_some());
            loop {
                let actual = fast.poll(slice);
                let mut expected = Poll::Yielded;
                for _ in 0..slice {
                    let mut host = FrameHost { frame: &mut reference, error: None };
                    match body.run(&mut host, &mut 1) {
                        Ok(crate::resumable_jit::Stop::Yielded) => (),
                        Ok(crate::resumable_jit::Stop::Complete(done)) => {
                            expected = reference.complete_segment(done.reply).unwrap(); break;
                        }
                        Err(e) => { expected = Poll::Failed(host.error.unwrap_or(Error::Machine(e))); break; }
                        Ok(crate::resumable_jit::Stop::Switched) => panic!("unexpected guest call"),
                    }
                }
                assert_eq!(actual, expected);
                let a = fast.statistics(); let b = reference.statistics();
                assert_eq!((a.steps,a.fuel_used,a.peak_memory_bytes), (b.steps,b.fuel_used,b.peak_memory_bytes));
                if actual != Poll::Yielded { break; }
                let a = fast.machine.as_ref().unwrap(); let b = reference.machine.as_ref().unwrap();
                assert_eq!((a.cursor,&a.registers), (b.cursor,&b.registers));
            }
        }
    }
}

#[test]
fn scalar_resume_revalidates_the_file_after_mutable_access() {
    let mut frame = frame(
        "async fn entry(n:u64)->u64{i:u64=0;while i<n{i+=1;}return i;}",
        &[Value::U64(8192)], Options::default(),
    );
    assert_eq!(frame.poll(256), Poll::Yielded);
    let machine = frame.machine.as_mut().unwrap();
    let body = machine.take_jit_body().unwrap().1;
    let kernel = body.scalar.as_ref().unwrap();
    let mut quantum = 256;
    kernel.run(machine, &frame.options, 0, &mut quantum, &mut frame.remaining, &mut frame.stats).unwrap();
    assert_eq!(quantum, 0);
    let n = machine.function.parameters[0];
    machine.registers[n.0] = Some(Value::I64(-1));
    let before = (machine.cursor, frame.remaining, frame.stats.steps);
    quantum = 256;
    kernel.run(machine, &frame.options, 0, &mut quantum, &mut frame.remaining, &mut frame.stats).unwrap();
    assert_eq!(quantum, 256);
    assert_eq!((machine.cursor, frame.remaining, frame.stats.steps), before);
}

#[test]
fn partial_scalar_phi_edges_preserve_signed_and_boolean_registers_at_yield() {
    let source = "async fn entry(n:u64,seed:i64)->i64 {
        i:u64=0; acc:i64=seed; flag=false; while i<n {
            if i==17 -> begin flag=true; end end
            if flag -> begin acc-=3; end; _ -> begin acc+=2; end end
            i+=1;
        } return acc; }";
    for slice in [1, 7, 256] {
        let args = [Value::U64(33), Value::I64(-41)];
        let mut actual = frame(source, &args, Options::default());
        let mut reference = frame(source, &args, Options::default());
        let body = reference.machine.as_mut().unwrap().take_jit_body().unwrap().1;
        assert!(body.scalar.is_some());
        loop {
            let result = actual.poll(slice);
            let mut expected = Poll::Yielded;
            for _ in 0..slice {
                let mut host = FrameHost { frame: &mut reference, error: None };
                match body.run(&mut host, &mut 1).unwrap() {
                    crate::resumable_jit::Stop::Yielded => (),
                    crate::resumable_jit::Stop::Complete(done) => {
                        expected = reference.complete_segment(done.reply).unwrap();
                        break;
                    }
                    crate::resumable_jit::Stop::Switched => panic!("unexpected guest call"),
                }
            }
            assert_eq!(result, expected);
            assert_eq!((actual.stats.steps, actual.remaining), (reference.stats.steps, reference.remaining));
            if result != Poll::Yielded {
                assert_eq!(result, Poll::Complete(Some(Value::I64(-55))));
                break;
            }
            let a = actual.machine.as_ref().unwrap();
            let b = reference.machine.as_ref().unwrap();
            assert_eq!((a.cursor, &a.registers), (b.cursor, &b.registers));
        }
    }
}

#[test]
fn funded_scalar_block_observes_cancellation_before_charging_entry() {
    let cancel = Arc::new(AtomicBool::new(false));
    let mut frame = frame(
        "async fn entry(n:u64)->u64{i:u64=0; total:u64=0; while i<n{total+=i; i+=1;}return total;}",
        &[Value::U64(8192)],
        Options { cancel: Some(cancel.clone()), ..Default::default() },
    );
    assert_eq!(frame.poll(256), Poll::Yielded);
    while frame.machine.as_ref().unwrap().cursor.entered {
        assert_eq!(frame.poll(1), Poll::Yielded);
    }
    let machine = frame.machine.as_mut().unwrap();
    let body = machine.take_jit_body().unwrap().1;
    let kernel = body.scalar.as_ref().unwrap();
    let before = (machine.cursor, frame.remaining, frame.stats.steps);
    cancel.store(true, Ordering::Release);
    let mut quantum = 256;
    // Enter the compiled kernel directly so the outer poll's precheck
    // cannot mask a missing cancellation check in the funded block.
    let result = kernel.run(machine, &frame.options, 0, &mut quantum,
                            &mut frame.remaining, &mut frame.stats);
    assert_eq!(result, Err(Error::Cancelled));
    assert_eq!(quantum, 256);
    assert_eq!((machine.cursor, frame.remaining, frame.stats.steps), before);
}

#[test]
fn cooperative_word_loop_observes_shared_cancellation_while_running(){
 let source="async fn entry(n:u64)->u64{i:u64=0;while i<n{i+=1;}return i;}";
 let cancel=Arc::new(AtomicBool::new(false));let ledger=Arc::new(SharedBudget::new(u64::MAX,64));
 let mut f=frame(source,&[Value::U64(u64::MAX)],Options{cancel:Some(cancel.clone()),shared:Some(ledger.clone()),fuel:u64::MAX,..Default::default()});
 let worker=std::thread::spawn(move||loop{match f.poll(16384){Poll::Yielded=>continue,done=>return done}});
 let until=Instant::now()+std::time::Duration::from_secs(3);
 while ledger.fuel_used()<600 && Instant::now()<until{std::thread::yield_now();}
 cancel.store(true,Ordering::Release);
 assert_eq!(worker.join().unwrap(),Poll::Failed(Error::Cancelled));
 assert!(ledger.fuel_used()>=600);
}

#[test]
fn mixed_frame_word_loop_preserves_live_text_and_large_register_sets() {
    // The additions force the same block to write across two initialization masks.
    let adds = "total+=1;".repeat(40);
    let source = format!("async fn entry(n:u64,text:String)->u64{{
        i:u64=0; total:u64=0; while i<n{{{adds}i+=1;}} return total+len(text);}}");
    let ast = ucellc_parser::parse(&source).unwrap();
    let executable = Executable::prepare(Arc::new(
        ucellc_async_mir::owned::lower_program(&ast, "entry").unwrap(),
    )).unwrap();
    let run = |slice: u32| {
        let mut frame = Frame::with_executable(Arc::new(CodeImage::new(1, [0;32], 1, ())),
            executable.clone(), &[Value::U64(7), Value::Text("alive".repeat(40))], Options::default()).unwrap();
        let body = frame.machine.as_mut().unwrap().take_jit_body().unwrap().1;
        assert!(body.scalar.is_some());
        let result = if slice == 0 {
            frame.stats.backend = "cranelift-jit";
            loop {
                let mut host = FrameHost {frame: &mut frame, error: None};
                match body.run(&mut host, &mut 1).unwrap() {
                    crate::resumable_jit::Stop::Complete(done) => break frame.complete_segment(done.reply).unwrap(),
                    crate::resumable_jit::Stop::Yielded => (),
                    _ => panic!("unexpected frame switch"),
                }
            }
        } else {
            loop { match frame.poll(slice) { Poll::Yielded => (), done => break done } }
        };
        assert_eq!(result, Poll::Complete(Some(Value::U64(480))));
        let stats = frame.statistics();
        (stats.steps, stats.fuel_used, stats.peak_memory_bytes)
    };
    let reference = run(0);
    for slice in [1, 17, 256, 16384] { assert_eq!(run(slice), reference); }
}

#[test]
fn machine_poll_one_yields_at_every_site_inside_ordinary_helper() {
    let source = "fn work(x:u64)->u64{a=x+1;b=a*2;c=b+3;d=c*4;e=d+5;return e+6;}
        fn entry(x:u64)->u64{return work(x);}";
    let ast = ucellc_parser::parse(source).unwrap();
    let functions: std::collections::HashMap<String, Arc<nested::Function>> = nested::lower(&ast)
        .unwrap()
        .into_iter()
        .map(|f| (f.name.clone(), Arc::new(f)))
        .collect();
    let entry = Arc::clone(&functions["entry"]);
    let image = Arc::new(CodeImage::new(1, [0; 32], 1, ()));
    let mut machine = Machine::with_functions(image, entry, Arc::new(functions), &[Value::U64(10)]).unwrap();
    let mut helper_yields = 0usize;
    let mut total_yields = 0usize;
    loop {
        match machine.poll(1) {
            crate::Poll::Yielded => {
                total_yields += 1;
                if machine.function.name == "work" {
                    helper_yields += 1;
                }
            }
            crate::Poll::Complete(done) => {
                assert_eq!(done.reply, Some(Value::U64(111)));
                break;
            }
            crate::Poll::Failed(fault) => panic!("unexpected fault: {fault:?}"),
        }
    }
    assert!(helper_yields >= 6, "expected per-site yields inside helper, got {helper_yields} (total {total_yields})");
}

#[test]
fn value_builtin_waits_for_slice_credit_and_charges_its_input_once() {
    let source = "async fn entry(text:String)->u64{
        data:Binary=std::text::encode_utf8(text); return len(data); }";
    let new_frame = || frame(source, &[Value::Text("abcdefgh".into())], Options::default());
    let mut f = new_frame();
    let loaded = f.statistics().fuel_used;

    assert_eq!(f.poll(1), Poll::Yielded);
    assert_eq!(f.statistics().fuel_used - loaded, 1, "only the block entry ran");

    assert_eq!(f.poll(1), Poll::Yielded);
    assert_eq!(f.statistics().fuel_used - loaded, 38, "the encoding ran once");

    assert_eq!(f.poll(1), Poll::Complete(Some(Value::U64(8))));
    assert_eq!(f.statistics().fuel_used - loaded, 38);

    let mut funded = new_frame();
    let loaded = funded.statistics().fuel_used;
    assert_eq!(funded.poll(4096), Poll::Complete(Some(Value::U64(8))));
    assert_eq!(funded.statistics().fuel_used - loaded, 38);
}

#[test]
fn async_call_to_ordinary_helper_charges_large_argument_copies() {
    let source = "fn measure(s:String)->u64{return len(s);}
        async fn entry(s:String)->u64{
            return measure(s);
        }";
    let run = |text: String| {
        let mut f = frame(source, &[Value::Text(text)], Options::default());
        let after_load = f.statistics().fuel_used;
        loop {
            match f.poll(4096) {
                Poll::Yielded => (),
                Poll::Complete(Some(Value::U64(total))) => {
                    return (total, f.statistics().fuel_used - after_load);
                }
                other => panic!("unexpected poll outcome: {other:?}"),
            }
        }
    };
    let (short_total, short_call_fuel) = run("a".repeat(8));
    let (long_total, long_call_fuel) = run("a".repeat(8192));
    assert_eq!(short_total, 8);
    assert_eq!(long_total, 8192);
    // Copying an 8 KiB string into the helper frame must charge ~128 more fuel than 8 B.
    assert!(
        long_call_fuel >= short_call_fuel + 100,
        "large argument copy was not charged: short={short_call_fuel}, long={long_call_fuel}"
    );
}

#[test]
fn async_call_charges_combined_small_array_arguments() {
    let one_arg = "fn take1(a:[u64;4])->u64{return a[0];}
        async fn entry(a:[u64;4])->u64{return take1(a);}";
    let many_args = "fn take4(a:[u64;4],b:[u64;4],c:[u64;4],d:[u64;4])->u64{return a[0]+b[1]+c[2]+d[3];}
        async fn entry(a:[u64;4])->u64{return take4(a,a,a,a);}";
    let arr = Value::Array(vec![Value::U64(1), Value::U64(2), Value::U64(3), Value::U64(4)]);
    let run = |src: &str| {
        let mut f = frame(src, std::slice::from_ref(&arr), Options::default());
        let after_load = f.statistics().fuel_used;
        loop {
            match f.poll(4096) {
                Poll::Yielded => (),
                Poll::Complete(Some(Value::U64(v))) => return (v, f.statistics().fuel_used - after_load),
                other => panic!("unexpected poll outcome: {other:?}"),
            }
        }
    };
    let (v1, fuel1) = run(one_arg);
    let (v4, fuel4) = run(many_args);
    assert_eq!((v1, v4), (1, 10));
    assert!(
        fuel4 > fuel1,
        "combined small-array arguments were not charged: take1={fuel1}, take4={fuel4}"
    );
}

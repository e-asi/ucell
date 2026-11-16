//! Compile-only CFG checks. No CER VM, timer, Actor or I/O is started.
use ucell_eval::{evaluate_with_runtime, ActorEntry, Diagnostic, Execution, Mode, Options, Runtime, shell::{Config, Session}};
use ucellc_async_mir::{owned::{self, SegmentExit}, session};

fn checked(label:&str,result:Result<Execution,Vec<Diagnostic>>)->Result<(),String>{
    let execution=result.map_err(|errors|format!("{label}: {errors:?}"))?;
    assert!(execution.checked_only && execution.outcome.reply.is_none() && execution.outcome.output.is_empty() && execution.outcome.error.is_none());
    println!("checked: {label}"); Ok(())
}
fn rejected(label:&str,result:Result<Execution,Vec<Diagnostic>>)->Result<(),String>{
    match result{Ok(_)=>Err(format!("{label}: expected rejection")),Err(errors) if errors.is_empty()=>Err(format!("{label}: missing diagnostic")),
        Err(_)=>{println!("rejected as expected: {label}");Ok(())}}
}
fn main()->Result<(),String>{
    let source=include_str!("../../../examples/async-control/main.cer");
    checked("async main: branches, loops and early returns",evaluate_with_runtime(source,Mode::Program,Options::default(),Runtime{check_only:true,..Runtime::default()}))?;
    checked("Actor state with an early-return branch",evaluate_with_runtime(source,Mode::Program,Options::default(),Runtime{check_only:true,
        actor:Some(ActorEntry{actor:"Counter".into(),handler:"Run".into(),arguments:vec!["5".into()]}),..Runtime::default()}))?;
    for (label,source) in [
        ("Owned result in either branch","async fn take(text:String)->String{text} async fn main()->String{let text=\"kept\";if true{return await take(text);}return await take(text);}"),
        ("loop consumes then reinitializes Owned root","async fn echo(text:String)->String{text} async fn main()->String{let text=\"x\";let count=0;while count<3{let reply=await echo(text);text=reply;count+=1;}return text;}"),
        ("nested lexical locals with the same spelling","async fn main()->i64{let value=0;if true{let local=1;{let next=local+1;await std::time::sleep_ms(0);value=next;}}else{let local=\"text\";await std::time::sleep_ms(0);print(local);}return value;}"),
        ("nested loops select the nearest break and continue","async fn main()->i64{let outer=0;let total=0;while outer<3{outer+=1;let inner=0;while inner<3{inner+=1;await std::time::sleep_ms(0);if inner==1{continue;}total+=1;break;}if outer==2{break;}}return total;}"),
        ("unit return before a timer","async fn main(){if true{return;}await std::time::sleep_ms(600000);}"),
        ("for await with continue and break","async fn step(value:i64)->i64{value+1} async fn main()->i64{let values=vec_from([1,2,3]);let total=0;for item in values{if item==2{continue;}let next=await step(item);total+=next;if total>8{break;}}return total;}"),
        ("Owned for elements use an independent snapshot","async fn echo(text:String)->String{text} async fn main()->u64{let texts:Vec<String>=vec_new();vec_push(texts,\"x\");let count:u64=0;for text in texts{let reply=await echo(text);count+=len(reply);vec_clear(texts);}return count+len(texts);}"),
        ("unbounded async loop is checked without execution","async fn main(){while true{await std::time::sleep_ms(600000);}}"),
    ]{
        checked(label,evaluate_with_runtime(source,Mode::Program,Options::default(),Runtime{check_only:true,..Runtime::default()}))?;
    }
    for (label,source) in [
        ("branch-local escape","async fn main()->i64{if true{let hidden=1;await std::time::sleep_ms(0);}return hidden;}"),
        ("wrong return on early branch","async fn main()->i64{if true{return false;}await std::time::sleep_ms(0);return 1;}"),
        ("use after move on one live branch","async fn take(text:String)->String{text} async fn main()->String{let text=\"x\";if true{let moved=await take(text);}await std::time::sleep_ms(0);return text;}"),
        ("match await remains unsupported","async fn main(){match true{true=>{await std::time::sleep_ms(0);},false=>{}}}"),
        ("nested expression await remains unsupported","async fn get()->i64{1} async fn main()->i64{if true{let result=1+await get();return result;}return 0;}"),
    ]{rejected(label,evaluate_with_runtime(source,Mode::Program,Options::default(),Runtime{check_only:true,..Runtime::default()}))?;}
    let io="async fn main()->Result<String,String>{if true{return await std::fs::read_text(\"not-read\",10);}return Err(\"skipped\");}";
    rejected("I/O in a branch still requires authorization",evaluate_with_runtime(io,Mode::Program,Options::default(),Runtime{check_only:true,..Runtime::default()}))?;
    checked("authorized branch I/O is compiled without execution",evaluate_with_runtime(io,Mode::Program,Options::default(),Runtime{
        check_only:true,io:Some(ucell_nested_vm::std_io::Config::default()),..Runtime::default()}))?;

    let source="async fn step(value:i64)->i64{value+1} async fn entry(flag:bool,saved:i64)->i64{let total=saved;if flag{let value=await step(total);total=value;}while total<4{await std::time::sleep_ms(0);total+=1;}return total;}";
    let ast=ucellc_parser::parse(source).map_err(|errors|format!("{errors:?}"))?;
    let owned=owned::lower_program(&ast,"entry").map_err(|error|error.0)?;owned.verify().map_err(|error|error.0)?;
    assert!(owned.entry().segments().iter().any(|segment|matches!(segment.exit,SegmentExit::Branch{..})));
    assert!(owned.entry().segments().iter().enumerate().any(|(index,segment)|matches!(segment.exit,SegmentExit::Jump{next,..} if next<=index)));
    let valid=session::lower(&ast,"entry",&[]).map_err(|error|error.0)?;
    let mut invalid=valid.clone();
    let branch=invalid.functions.get_mut("entry").unwrap().segments.iter_mut().find(|segment|matches!(segment.exit,session::Exit::Branch{..})).unwrap();
    let session::Exit::Branch{yes,..}=&mut branch.exit else{unreachable!()};yes.slots.push(usize::MAX);
    assert!(invalid.verify().is_err());
    let mut invalid=valid.clone();
    let await_=invalid.functions.get_mut("entry").unwrap().segments.iter_mut().find(|segment|matches!(segment.exit,session::Exit::Await{..})).unwrap();
    let session::Exit::Await{next,..}=&mut await_.exit else{unreachable!()};*next=usize::MAX;
    assert!(invalid.verify().is_err());
    println!("checked: graph back edges and corrupted projection/resume rejection");

    let mut shell=Session::new(Config{check_only:true,..Config::default()}).map_err(|errors|format!("{errors:?}"))?;
    for source in [
        "let count:i64=0;", "let text:String=\"kept\";",
        "async fn step(value:i64)->i64{if value<0{return value;}await std::time::sleep_ms(600000);return value+1;}",
        "while count<4{count+=1;if count==2{continue;}let next=await step(count);if next>3{break;}str_push(text,\"!\");}count",
        "if count>0{let suffix=\"branch\";await std::time::sleep_ms(0);str_push(text,suffix);}else{await std::time::sleep_ms(0);count=1;}text",
    ]{checked(source,shell.submit(source))?;}
    let bindings=shell.bindings().into_iter().map(|(name,shape)|(name.to_owned(),shape.clone())).collect::<Vec<_>>();
    rejected("failed branch does not replace Shell context",shell.submit("if true{await std::time::sleep_ms(0);let moved=text;}"))?;
    rejected("Shell still has no I/O driver inside branches",shell.submit("async fn hidden_io(){if true{let reply=await std::fs::read_text(\"not-read\",10);}}"))?;
    assert_eq!(shell.bindings().into_iter().map(|(name,shape)|(name.to_owned(),shape.clone())).collect::<Vec<_>>(),bindings);
    checked("old context after rejected branch",shell.submit("await step(count)"))?;
    Ok(())
}

//! Static integration checks; no CER VM, timer, Actor or I/O is started.
use ucell_eval::{evaluate_with_runtime, Diagnostic, Execution, Mode, Options, Runtime,
    shell::{Config, Session}};

fn checked(label: &str, result: Result<Execution, Vec<Diagnostic>>) -> Result<(), String> {
    let execution = result.map_err(|errors| format!("{label}: {errors:?}"))?;
    assert!(execution.checked_only);
    assert!(execution.outcome.reply.is_none() && execution.outcome.output.is_empty()
        && execution.outcome.error.is_none());
    println!("checked: {label}");
    Ok(())
}
fn rejected(label: &str, result: Result<Execution, Vec<Diagnostic>>) -> Result<(), String> {
    match result {
        Ok(_) => Err(format!("{label}: expected rejection")),
        Err(errors) if errors.is_empty() => Err(format!("{label}: missing diagnostic")),
        Err(_) => { println!("rejected as expected: {label}"); Ok(()) }
    }
}
fn main() -> Result<(), String> {
    let source = include_str!("../../../examples/async-inference/main.cer");
    checked("async main with inferred Result and nominal locals", evaluate_with_runtime(source,
        Mode::Program, Options::default(), Runtime { check_only: true, ..Runtime::default() }))?;
    checked("async Actor Handler with inferred await local", evaluate_with_runtime(source,
        Mode::Program, Options::default(), Runtime { check_only: true,
            actor: Some(ucell_eval::ActorEntry { actor: "Counter".into(), handler: "Next".into(), arguments: vec![] }),
            ..Runtime::default() }))?;
    for (label, source) in [
        ("container inference", "async fn main()->Vec<i64>{values=vec_from([1,2]);total=len(values);await std::time::sleep_ms(total);return values;}"),
        ("Map and Binary inference", "async fn main()->u64{values=#{1=>\"one\"};bytes=<<1,2,3>>;await std::time::sleep_ms(0);return len(values)+len(bytes);}"),
        ("nested scope locals stay local", "async fn main()->i64{value=3;{hidden=true;print_bool(hidden);}await std::time::sleep_ms(0);return value;}"),
    ] {
        checked(label, evaluate_with_runtime(source, Mode::Program, Options::default(),
            Runtime { check_only: true, ..Runtime::default() }))?;
    }
    for (label, source) in [
        ("explicit annotation mismatch", "async fn get()->u64{1} async fn main()->u64{value:bool=await get();return 1;}"),
        ("unknown prefix local", "async fn main()->i64{value=missing;await std::time::sleep_ms(0);return 1;}"),
        ("escaped nested binding", "async fn main()->i64{{hidden=1;}await std::time::sleep_ms(0);return hidden;}"),
        ("ambiguous constructor", "async fn main(){value=None();await std::time::sleep_ms(0);}"),
        ("moved Owned value", "async fn get()->String{\"x\"} async fn main()->String{text=await get();moved=text;return text;}"),
        ("nested await remains unsupported", "async fn get()->i64{1} async fn main()->i64{value=1+await get();return value;}"),
    ] {
        rejected(label, evaluate_with_runtime(source, Mode::Program, Options::default(),
            Runtime { check_only: true, ..Runtime::default() }))?;
    }
    // Inferred annotations must leave both process-local frame protocols
    // byte-for-byte equivalent at the typed plan level.
    let source = "async fn step(value:u64)->u64{next=value+1;await std::time::sleep_ms(0);return next;} async fn entry(value:u64)->u64{result=await step(value);return result;}";
    let explicit = source.replace("next=", "next:u64=").replace("result=", "result:u64=");
    let ast = ucellc_parser::parse(source).map_err(|errors| format!("{errors:?}"))?;
    let explicit = ucellc_parser::parse(&explicit).map_err(|errors| format!("{errors:?}"))?;
    assert_eq!(ucellc_async_mir::owned::lower_program(&ast, "entry").map_err(|e|e.0)?,
        ucellc_async_mir::owned::lower_program(&explicit, "entry").map_err(|e|e.0)?);
    assert_eq!(ucellc_async_mir::session::lower(&ast, "entry", &[]).map_err(|e|e.0)?,
        ucellc_async_mir::session::lower(&explicit, "entry", &[]).map_err(|e|e.0)?);
    println!("checked: inferred and explicit plans agree in both async protocols");
    let mut session = Session::new(Config { check_only: true, ..Config::default() })
        .map_err(|errors| format!("{errors:?}"))?;
    for source in [
        "saved:u64=3;",
        "async fn step(value:u64)->u64{next=value+1;await std::time::sleep_ms(600000);return next;}",
        "async fn dependent(value:u64)->u64{next=await step(value);return next+1;}",
        "answer=await dependent(saved);",
        "async fn echo(text:String)->String{result=clone(text);await std::time::sleep_ms(0);return result;}",
        "text=await echo(\"saved\");",
    ] { checked(source, session.submit(source))?; }
    let bindings = session.bindings().into_iter().map(|(name, shape)| (name.to_owned(), shape.clone())).collect::<Vec<_>>();
    for source in [
        "async fn step(value:u64)->bool{result=true;return result;}",
        "async fn unused(){value=missing;await std::time::sleep_ms(0);}",
        "await echo(text)",
    ] {
        rejected(source, session.submit(source))?;
        assert_eq!(session.bindings().into_iter().map(|(name, shape)| (name.to_owned(), shape.clone())).collect::<Vec<_>>(), bindings);
    }
    checked("previous helper after rejected replacement", session.submit("await dependent(saved)"))?;
    checked("previous Owned binding after rejected consumption", session.submit("text"))?;
    Ok(())
}

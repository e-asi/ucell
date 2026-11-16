//! Compile-only async Shell integration example. No CER VM or timer is run.
//! Execute with `cargo run -p ucell-eval --example shell_async_check --locked`.
use std::{fs, time::{SystemTime, UNIX_EPOCH}};
use ucell_eval::{Diagnostic, Execution, shell::{Config, Session}};

fn checked(label: &str, result: Result<Execution, Vec<Diagnostic>>) -> Result<(), String> {
    let execution = result.map_err(|errors| format!("{label}: {errors:?}"))?;
    assert!(execution.checked_only);
    assert!(execution.outcome.reply.is_none() && execution.outcome.output.is_empty() && execution.outcome.error.is_none());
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
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|error| error.to_string())?.as_nanos();
    let root = std::env::temp_dir().join(format!("ucell-shell-async-check-{}-{stamp}", std::process::id()));
    fs::create_dir(&root).map_err(|error| error.to_string())?;
    fs::create_dir(root.join("app")).map_err(|error| error.to_string())?;
    println!("static-check fixtures retained at {}", root.display());
    let path = root.join("app/steps.cer");
    let original = "module app.steps; struct Counter { value:i64 } async fn step(value:i64)->i64 { await std::time::sleep_ms(600000); return value+1; }";
    fs::write(&path, original).map_err(|error| error.to_string())?;
    let mut session = Session::new(Config { check_only: true, module_root: root, ..Config::default() })
        .map_err(|errors| format!("{errors:?}"))?;
    checked("load async library", session.load_module("app.steps"))?;
    for source in [
        "let count=await step(1);",
        "let counter:Counter=Counter{value:count};",
        "async fn later(value:i64)->i64 { return await step(value); }",
        "await later(count)",
        "async fn take(text:String)->String { return text; }",
        "async fn relay(text:String)->String { let result:String=await take(text); return result; }",
        "let label:String=\"retained\";",
        "let returned=await relay(clone(label));",
        "await std::time::sleep_ms(600000);",
    ] { checked(source, session.submit(source))?; }
    let bindings = session.bindings().into_iter().map(|(name, shape)| (name.to_owned(), shape.clone())).collect::<Vec<_>>();
    for source in [
        "await take(label)",
        "let invalid:i64=await std::time::sleep_ms(1);",
        "let nested:i64=1+await later(1);",
        "match false { true=>{await std::time::sleep_ms(1);}, false=>{} }",
        "await std::fs::read_text(\"unused\",10)",
        "async fn hidden_io()->Result<String,String> { return await std::fs::read_text(\"unused\",10); }",
        "async fn later(value:i64)->bool { return true; }",
    ] {
        // The last replacement below is valid unless a dependent definition
        // fixes its result type; establish that dependency before checking it.
        if source.starts_with("async fn later") {
            checked("dependent async helper", session.submit("async fn dependent(value:i64)->i64 { return await later(value); }"))?;
        }
        rejected(source, session.submit(source))?;
        assert_eq!(session.bindings().into_iter().map(|(name, shape)| (name.to_owned(), shape.clone())).collect::<Vec<_>>(), bindings);
    }
    checked("old helper after rejected definition", session.submit("await later(count)"))?;
    checked("old Owned binding after rejected consumption", session.submit("label"))?;

    fs::write(&path, original.replace("value+1", "value+2")).map_err(|error| error.to_string())?;
    checked("compatible async reload", session.reload_modules())?;
    checked("old bindings after compatible reload", session.submit("await later(counter.value)"))?;
    fs::write(&path, "module app.steps; struct Counter { value:i64 } fn step(value:i64)->i64 { return value; }")
        .map_err(|error| error.to_string())?;
    rejected("async changed to sync under existing await", session.reload_modules())?;
    checked("committed async snapshot survives rejected reload", session.submit("await later(count)"))?;
    fs::write(&path, original.replace("value:i64 }", "value:i64, extra:i64 }")).map_err(|error| error.to_string())?;
    rejected("async module layout change with retained value", session.reload_modules())?;
    checked("old module value remains typed", session.submit("counter.value"))?;
    assert!(session.drop_binding("counter"));
    checked("layout replacement after dropping affected binding", session.reload_modules())?;
    checked("new module layout", session.submit("let counter:Counter=Counter{value:count,extra:2};"))?;
    session.reset();
    assert!(session.bindings().is_empty() && session.definitions().is_empty() && session.modules().is_empty());
    println!("async static checks complete; no CER code, timer wait or runtime rollback checks executed");
    Ok(())
}

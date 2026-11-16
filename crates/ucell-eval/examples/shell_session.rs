//! Typed-value Shell embedding example; this feature-development example has
//! not been executed. Compile with:
//! `cargo check -p ucell-eval --example shell_session --locked`.
use ucell_eval::shell::{Config, Session};

fn main() -> Result<(), String> {
    let mut session = Session::new(Config::default())
        .map_err(|errors| format!("{errors:?}"))?;

    // Each submission executes once. Saved values are passed to the next
    // submission directly, without replaying their initializer expressions.
    for source in [
        "let count:i64=2;",
        "count += 3;",
        "count",
        "let values:Vec<i64>=vec_new();",
        "vec_push(values,count);",
        "values",
        "fn twice(value:i64)->i64 { return value*2; }",
        "twice(count)",
        "fn identity(value:String)->String { return value; }",
        "let label:String=\"ucell\";",
        "identity(clone(label))",
    ] {
        let execution = session.submit(source).map_err(|errors| format!("{errors:?}"))?;
        if let Some(error) = execution.outcome.error {
            return Err(error.to_string());
        }
        println!("{source}: {:?}", execution.outcome.reply);
    }

    for (name, shape) in session.bindings() {
        println!("binding {name}: {shape:?}");
    }
    for definition in session.definitions() {
        println!("definition {definition}");
    }
    println!("dropped label: {}", session.drop_binding("label"));
    session.reset();
    Ok(())
}

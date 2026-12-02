use std::{env, fs, path::PathBuf};
fn main() {
    println!("cargo:rustc-env=UCELL_OBSERVER_TARGET={}", std::env::var("TARGET").expect("Cargo target triple"));
    let file = "assets/observer.html";
    println!("cargo:rerun-if-changed={file}");
    let html = fs::read_to_string(file).expect("read Observer frontend");
    let mut literal = String::new();
    for c in html.chars() {
        match c {
            '\\' => literal.push_str("\\\\"),
            '"' => literal.push_str("\\\""),
            '\n' => literal.push_str("\\n"),
            '\r' => {}
            '\t' => literal.push_str("\\t"),
            c => literal.push(c),
        }
    }
    let module =
        format!("module std_observer_assets; pub fn page()->String{{return \"{literal}\";}}");
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("observer_assets.cer"),
        module,
    )
    .expect("emit Observer .cer module");
}

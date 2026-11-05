//! Emit a compiler-generated stackless native Actor Handler to LLVM IR.
//! This tool emits source; it does not invoke a system linker or load code.
use std::path::PathBuf;
use ucell_nested_vm::actor::ActorPlan;
use ucellc_parser::parse;

fn main(){
    let output=std::env::args_os().nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(||PathBuf::from("ucell_counter_stackless.ll"));
    let ast=parse(include_str!("../../program.cer"))
        .expect("valid Counter Actor source");
    let plan=ActorPlan::compile(&ast,"Counter",1)
        .expect("typed Counter Handler plan");
    let machine=plan.native_machine(7)
        .expect("native LLVM stackless Handler");
    std::fs::write(&output,&machine.llvm_ir)
        .expect("LLVM IR output path writable");
    println!("LLVM IR: {}",output.display());
    println!("Handler: {}",machine.entry_symbol);
    println!("Frame bytes: {}",machine.layout.size);
    println!("Steps: {}",machine.step_count);
    println!("Frame fingerprint: {:02x?}",machine.layout.fingerprint);
}

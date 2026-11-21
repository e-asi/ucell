//! Emit a compiler-generated stackless native Actor Handler to LLVM IR.
//! This tool emits source; it does not invoke a system linker or load code.
use std::path::PathBuf;
use ucell_nested_vm::actor::ActorPlan;
use ucell_code_lifetime::CodeImage;
use ucellc_parser::parse;

fn main(){
    let output=std::env::args_os().nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(||PathBuf::from("ucell_counter_stackless.ll"));
    let ast=parse(include_str!("../../program.cer"))
        .expect("valid Counter Actor source");
    let plan=ActorPlan::compile(&ast,"Counter",1)
        .expect("typed Counter Handler plan");
    let machine=plan.native_machine(1)
        .expect("native LLVM stackless Handler");
    std::fs::write(&output,&machine.llvm_ir)
        .expect("LLVM IR output path writable");
    // Example-only identity, NOT a real authenticated release.
    // Production must use release_id from the signed build artifact.
    let demo=CodeImage::new(1,[1;32],1,());
    let desc=plan.native_descriptor(1,&demo)
        .expect("compile native release descriptor");
    assert_eq!(machine.entry_symbol,desc.symbol);
    assert_eq!(machine.layout.fingerprint,desc.frame_fingerprint);
    let manifest=output.with_extension("handler.txt");
    let hex=|bytes:&[u8]|->String{
        bytes.iter().map(|byte|format!("{byte:02x}")).collect()
    };
    std::fs::write(&manifest,format!(
        "handler_id={}\ncode_version={}\nrelease_id={}\nstate_schema={}\nactor_type_id={}\nhandler_directory_hash={}\nabi_major={}\nsymbol={}\nframe_size={}\nframe_fingerprint={}\n",
        desc.handler_id,desc.code_version,hex(&desc.release_id),
        desc.state_schema,desc.actor_type_id,
        hex(&desc.handler_directory_hash),desc.abi_major,desc.symbol,desc.frame_size,
        hex(&desc.frame_fingerprint),
    )).expect("descriptor output path writable");
    println!("LLVM IR: {}",output.display());
    println!("Example descriptor (UNSIGNED): {}",manifest.display());
    println!("Handler: {}",machine.entry_symbol);
    println!("Frame bytes: {}",machine.layout.size);
    println!("Steps: {}",machine.step_count);
}

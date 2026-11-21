//! Explicit local host controls. The reader never evaluates CER or accepts
//! business messages. Stop bypasses the bounded queue to wake a busy service.
use std::{io,sync::{Arc,mpsc::{self,Receiver},atomic::{AtomicU64,Ordering}}};
use ucell_nested_vm::process::Context;
pub(super) enum Command{Info,Error(&'static str)}
pub(super) struct Input{pub receiver:Receiver<Command>,lost:Arc<AtomicU64>}
fn command(line:&str)->Result<Option<Command>,()>{match line.trim(){""=>Ok(None),":info"=>Ok(Some(Command::Info)),":stop"|":quit"=>Err(()),_=>Ok(Some(Command::Error("unknown node control command; use :info or :stop")))}}
impl Input{
 pub(super) fn start(process:Context)->io::Result<Self>{
  let(sender,receiver)=mpsc::sync_channel(16);let lost=Arc::new(AtomicU64::new(0));let dropped=lost.clone();
  std::thread::Builder::new().name("ucell-node-control".into()).spawn(move||{
   let input=io::stdin();let mut input=input.lock();
   loop{
    let line=match super::resident::read_line(&mut input){Ok(Some(line))=>line,Ok(None)=>break,Err(_)=>{let _=sender.try_send(Command::Error("node control input disabled: invalid or oversized UTF-8 frame"));break;}};
    let next=match command(&line){Ok(Some(command))=>command,Ok(None)=>continue,Err(())=>{process.request_shutdown();break;}};
    if sender.try_send(next).is_err(){dropped.fetch_add(1,Ordering::Relaxed);}
   }
  })?;Ok(Self{receiver,lost})
 }
 pub(super) fn take_lost(&self)->u64{self.lost.swap(0,Ordering::AcqRel)}
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn frozen_deploy_control_only_accepts_local_commands_without_echoing_input(){assert!(matches!(command(":info\n"),Ok(Some(Command::Info))));assert!(command(":stop").is_err());assert!(matches!(command("secret=must-not-be-echoed"),Ok(Some(Command::Error(message))) if !message.contains("secret")));}
}

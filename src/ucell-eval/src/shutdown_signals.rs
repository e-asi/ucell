//! Console callbacks only publish a flag. Guest cleanup runs on its ordinary
//! scheduled turns. OS-forced termination and console-close have no grace.
use std::sync::{Arc,OnceLock,atomic::{AtomicBool,Ordering}};
static FLAG:OnceLock<Arc<AtomicBool>>=OnceLock::new();
pub(crate) fn flag()->Arc<AtomicBool>{Arc::clone(FLAG.get_or_init(||Arc::new(AtomicBool::new(false))))}
pub(crate) struct Guard;
#[cfg(windows)]
#[link(name="kernel32")]
extern "system"{fn SetConsoleCtrlHandler(handler:Option<unsafe extern "system" fn(u32)->i32>,add:i32)->i32;}
#[cfg(windows)]
unsafe extern "system" fn callback(event:u32)->i32{
 if event>1{return 0;}
 if let Some(flag)=FLAG.get(){flag.store(true,Ordering::Release);1}else{0}
}
impl Guard{
 pub(crate) fn install()->Result<Self,String>{
  flag().store(false,Ordering::Release);
  #[cfg(windows)]
  if unsafe{SetConsoleCtrlHandler(Some(callback),1)}==0{return Err(format!("cannot register console shutdown notification: {}",std::io::Error::last_os_error()));}
  Ok(Self)
 }
}
impl Drop for Guard{fn drop(&mut self){#[cfg(windows)]unsafe{SetConsoleCtrlHandler(Some(callback),0);}}}
#[cfg(all(test,windows))]
mod tests{
 use super::*;
 #[test]
 fn frozen_deploy_console_callback_publishes_only_the_shutdown_flag(){
  let guard=Guard::install().unwrap();let signal=flag();assert!(!signal.load(Ordering::Acquire));assert_eq!(unsafe{callback(0)},1);assert!(signal.load(Ordering::Acquire));signal.store(false,Ordering::Release);assert_eq!(unsafe{callback(2)},0);assert!(!signal.load(Ordering::Acquire));drop(guard);
 }
}

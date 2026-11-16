//! Optional aggregate timings. Default builds contain only inlined no-op spans.
#[derive(Clone,Copy)]
pub enum Stage{ActorStart,ProgramVerify,PlanVerify,MachineBuild,MachineVerify,Run,Commit}
pub struct Sample{pub name:&'static str,pub count:u64,pub nanoseconds:u64}
const NAMES:[&str;7]=["actor_start_inclusive","program_verify","plan_verify","machine_build_inclusive","machine_verify","vm_run","actor_commit"];
#[cfg(feature="actor-profile")]
mod enabled{
 use super::*;use std::sync::atomic::{AtomicU64,Ordering};use std::time::Instant;
 struct Metric{count:AtomicU64,nanos:AtomicU64}
 static METRICS:[Metric;7]=[const{Metric{count:AtomicU64::new(0),nanos:AtomicU64::new(0)}};7];
 pub struct Span{stage:usize,start:Instant}
 impl Span{pub fn new(stage:Stage)->Self{Self{stage:stage as usize,start:Instant::now()}}}
 impl Drop for Span{fn drop(&mut self){let m=&METRICS[self.stage];m.nanos.fetch_add(self.start.elapsed().as_nanos()as u64,Ordering::Relaxed);m.count.fetch_add(1,Ordering::Relaxed);}}
 pub fn reset(){for m in &METRICS{m.count.store(0,Ordering::Relaxed);m.nanos.store(0,Ordering::Relaxed);}}
 pub fn snapshot()->Vec<Sample>{METRICS.iter().enumerate().map(|(i,m)|Sample{name:NAMES[i],count:m.count.load(Ordering::Relaxed),nanoseconds:m.nanos.load(Ordering::Relaxed)}).collect()}
}
#[cfg(feature="actor-profile")]pub use enabled::{Span,reset,snapshot};
#[cfg(not(feature="actor-profile"))]
pub struct Span;
#[cfg(not(feature="actor-profile"))]
impl Span{#[inline(always)]pub fn new(_:Stage)->Self{Self}}
#[cfg(not(feature="actor-profile"))]pub fn reset(){}
#[cfg(not(feature="actor-profile"))]pub fn snapshot()->Vec<Sample>{let _=NAMES;vec![]}

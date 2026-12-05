#[cfg(windows)]
#[path = "../slot-directory/affinity.rs"]
mod affinity;
#[cfg(windows)]
mod measure;
#[cfg(windows)]
mod workers;
#[cfg(windows)]
fn main() {
    measure::main();
}
#[cfg(not(windows))]
fn main() {
    panic!("T2.4 requires the Windows physical-core affinity configuration");
}

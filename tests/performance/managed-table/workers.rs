use std::{collections::BTreeSet, mem::size_of};
use windows_sys::Win32::{
    Foundation::*,
    System::{Diagnostics::ToolHelp::*, SystemInformation::GROUP_AFFINITY, Threading::*},
};

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

pub fn threads() -> BTreeSet<u32> {
    unsafe {
        let snap = Handle(CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0));
        assert_ne!(snap.0, INVALID_HANDLE_VALUE);
        let mut e = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        let mut ids = BTreeSet::new();
        assert_ne!(Thread32First(snap.0, &mut e), 0);
        loop {
            if e.th32OwnerProcessID == GetCurrentProcessId() {
                ids.insert(e.th32ThreadID);
            }
            e.dwSize = size_of::<THREADENTRY32>() as u32;
            if Thread32Next(snap.0, &mut e) == 0 {
                assert_eq!(GetLastError(), ERROR_NO_MORE_FILES);
                break;
            }
        }
        ids
    }
}

pub struct Pins(Vec<(Handle, usize)>);
impl Pins {
    // Vm::new starts only its scheduler workers. Refuse an ambiguous thread delta.
    pub fn set(before: BTreeSet<u32>, cpus: &[usize]) -> Self {
        let now = threads();
        let ids: Vec<_> = now.difference(&before).copied().collect();
        assert_eq!(ids.len(), cpus.len(), "unexpected VM worker count");
        let mut pins = Vec::new();
        for (id, &cpu) in ids.into_iter().zip(cpus) {
            unsafe {
                let h = Handle(OpenThread(
                    THREAD_SET_INFORMATION | THREAD_QUERY_INFORMATION,
                    0,
                    id,
                ));
                assert!(!h.0.is_null());
                assert_eq!(GetProcessIdOfThread(h.0), GetCurrentProcessId());
                assert_ne!(SetThreadAffinityMask(h.0, 1usize << cpu), 0);
                pins.push((h, cpu));
            }
        }
        let p = Self(pins);
        p.check();
        p
    }
    pub fn check(&self) {
        for (h, cpu) in &self.0 {
            unsafe {
                let mut g = GROUP_AFFINITY::default();
                assert_ne!(GetThreadGroupAffinity(h.0, &mut g), 0);
                assert_eq!((g.Group, g.Mask), (0, 1usize << cpu));
            }
        }
    }
}

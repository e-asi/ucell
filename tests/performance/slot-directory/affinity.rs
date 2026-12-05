use serde_json::{json, Value};
use std::{io, mem::size_of, ptr};
use windows_sys::Win32::System::{SystemInformation::*, Threading::*};

fn check(success: bool) {
    assert!(
        success,
        "Windows affinity API failed: {}",
        io::Error::last_os_error()
    );
}

pub fn mask() -> usize {
    let (mut process, mut system) = (0, 0);
    unsafe {
        check(GetProcessAffinityMask(GetCurrentProcess(), &mut process, &mut system) != 0);
    }
    process
}

// Limit this benchmark to one processor group so logical indices map unambiguously to mask bits.
pub fn topology() -> Value {
    let allowed = mask();
    let mut cpus = Vec::new();
    unsafe {
        assert_eq!(
            GetActiveProcessorGroupCount(),
            1,
            "multi-group hosts require an explicit group selection"
        );
        let mut bytes = 0;
        GetSystemCpuSetInformation(ptr::null_mut(), 0, &mut bytes, GetCurrentProcess(), 0);
        assert!(bytes > 0);
        let mut buf = vec![0u64; (bytes as usize).div_ceil(8)];
        check(
            GetSystemCpuSetInformation(
                buf.as_mut_ptr().cast(),
                bytes,
                &mut bytes,
                GetCurrentProcess(),
                0,
            ) != 0,
        );
        let mut pos = 0;
        while pos < bytes as usize {
            assert!(bytes as usize - pos >= size_of::<SYSTEM_CPU_SET_INFORMATION>());
            let item = ptr::read_unaligned(
                buf.as_ptr()
                    .cast::<u8>()
                    .add(pos)
                    .cast::<SYSTEM_CPU_SET_INFORMATION>(),
            );
            assert!(
                item.Size as usize >= size_of::<SYSTEM_CPU_SET_INFORMATION>()
                    && pos + item.Size as usize <= bytes as usize
            );
            if item.Type == CpuSetInformation {
                let c = item.Anonymous.CpuSet;
                let flags = c.Anonymous1.AllFlags as u32;
                let eligible = c.Group == 0
                    && allowed & (1 << c.LogicalProcessorIndex) != 0
                    && flags & SYSTEM_CPU_SET_INFORMATION_PARKED == 0
                    && (flags & SYSTEM_CPU_SET_INFORMATION_ALLOCATED == 0
                        || flags & SYSTEM_CPU_SET_INFORMATION_ALLOCATED_TO_TARGET_PROCESS != 0);
                cpus.push(json!({"cpu":c.LogicalProcessorIndex,"core":c.CoreIndex,"group":c.Group,"llc":c.LastLevelCacheIndex,
                    "numa":c.NumaNodeIndex,"flags":flags,"eligible":eligible}));
            }
            pos += item.Size as usize;
        }
    }
    json!({"allowed_mask":format!("{allowed:#x}"), "cpus":cpus})
}

pub fn restrict(cpus: &[usize]) {
    let requested = cpus.iter().fold(0, |m, i| m | (1usize << i));
    assert_eq!(requested & mask(), requested);
    unsafe {
        check(SetProcessAffinityMask(GetCurrentProcess(), requested) != 0);
    }
    assert_eq!(mask(), requested);
}

pub fn pin(cpu: usize) {
    unsafe {
        check(SetThreadAffinityMask(GetCurrentThread(), 1usize << cpu) != 0);
    }
    verify(cpu);
}

pub fn verify(cpu: usize) {
    unsafe {
        let mut g = GROUP_AFFINITY::default();
        check(GetThreadGroupAffinity(GetCurrentThread(), &mut g) != 0);
        assert_eq!((g.Group, g.Mask), (0, 1usize << cpu));
        assert_eq!(GetCurrentProcessorNumber(), cpu as u32);
    }
}

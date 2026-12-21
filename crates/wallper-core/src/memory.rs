#[cfg(windows)]
use std::collections::HashSet;
#[cfg(windows)]
use windows::Win32::{
    Foundation::CloseHandle,
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        ProcessStatus::{
            K32GetProcessMemoryInfo as WinGetProcMem, PROCESS_MEMORY_COUNTERS as WIN_PMC,
            PROCESS_MEMORY_COUNTERS_EX2 as WIN_PMC_EX2,
        },
        Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
    },
};
#[cfg(windows)]
use windows_sys::Win32::Foundation::HANDLE;
#[cfg(windows)]
use windows_sys::Win32::System::ProcessStatus::{
    K32EmptyWorkingSet, K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    PROCESS_MEMORY_COUNTERS_EX2,
};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::GetCurrentProcess;

#[derive(Debug, Clone, Copy)]
pub struct ProcessMemorySnapshot {
    pub working_set_mb: f64,
    pub private_working_set_mb: f64,
    pub private_bytes_mb: f64,
}

#[cfg(windows)]
pub fn query_process_memory() -> ProcessMemorySnapshot {
    unsafe {
        let proc: HANDLE = GetCurrentProcess();
        let mut counters: PROCESS_MEMORY_COUNTERS_EX2 = core::mem::zeroed();
        counters.cb = core::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
        let ok = K32GetProcessMemoryInfo(
            proc,
            (&mut counters as *mut PROCESS_MEMORY_COUNTERS_EX2).cast::<PROCESS_MEMORY_COUNTERS>(),
            counters.cb,
        );
        if ok != 0 {
            const MB: f64 = 1024.0 * 1024.0;
            let round2 = |b: usize| (b as f64 / MB * 100.0).round() / 100.0;
            ProcessMemorySnapshot {
                working_set_mb: round2(counters.WorkingSetSize),
                private_working_set_mb: round2(counters.PrivateWorkingSetSize),
                private_bytes_mb: round2(counters.PrivateUsage),
            }
        } else {
            ProcessMemorySnapshot {
                working_set_mb: 0.0,
                private_working_set_mb: 0.0,
                private_bytes_mb: 0.0,
            }
        }
    }
}

/// Sums `wallper-core` memory together with `wallper-web-host.exe` + descendant `msedgewebview2.exe`
/// processes when a web wallpaper host is active.
#[cfg(windows)]
pub fn query_process_tree_memory(extra_root_pid: Option<u32>) -> ProcessMemorySnapshot {
    let base = query_process_memory();
    let Some(web_pid) = extra_root_pid else {
        return base;
    };

    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return base;
        };
        let mut entries: Vec<(u32, u32)> = Vec::new();
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                entries.push((entry.th32ProcessID, entry.th32ParentProcessID));
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);

        let mut tree: HashSet<u32> = HashSet::new();
        tree.insert(web_pid);
        let mut expanded = true;
        while expanded {
            expanded = false;
            for &(pid, ppid) in &entries {
                if tree.contains(&ppid) && tree.insert(pid) {
                    expanded = true;
                }
            }
        }

        let mut extra_ws = 0usize;
        let mut extra_priv_ws = 0usize;
        let mut extra_commit = 0usize;
        for pid in tree {
            if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                let mut counters: WIN_PMC_EX2 = std::mem::zeroed();
                counters.cb = std::mem::size_of::<WIN_PMC_EX2>() as u32;
                let ok = WinGetProcMem(
                    h,
                    (&mut counters as *mut WIN_PMC_EX2).cast::<WIN_PMC>(),
                    counters.cb,
                );
                if ok.as_bool() {
                    extra_ws += counters.WorkingSetSize;
                    extra_priv_ws += counters.PrivateWorkingSetSize;
                    extra_commit += counters.PrivateUsage;
                }
                let _ = CloseHandle(h);
            }
        }

        const MB: f64 = 1024.0 * 1024.0;
        let round2 = |v: f64| (v * 100.0).round() / 100.0;
        ProcessMemorySnapshot {
            working_set_mb: round2(base.working_set_mb + extra_ws as f64 / MB),
            private_working_set_mb: round2(
                base.private_working_set_mb + extra_priv_ws as f64 / MB,
            ),
            private_bytes_mb: round2(base.private_bytes_mb + extra_commit as f64 / MB),
        }
    }
}

/// Hints Windows to trim idle pages from the working set when paused.
#[cfg(windows)]
pub fn trim_working_set() {
    unsafe {
        let proc: HANDLE = GetCurrentProcess();
        let _ = K32EmptyWorkingSet(proc);
    }
}

#[cfg(target_os = "macos")]
pub fn query_process_memory() -> ProcessMemorySnapshot {
    use crate::macos_objc::{
        MACH_TASK_BASIC_INFO, MACH_TASK_BASIC_INFO_COUNT, MachTaskBasicInfo, mach_task_self,
        task_info,
    };
    let mut info = MachTaskBasicInfo::default();
    let mut count = MACH_TASK_BASIC_INFO_COUNT;
    let kr = unsafe {
        task_info(
            mach_task_self(),
            MACH_TASK_BASIC_INFO,
            (&mut info as *mut MachTaskBasicInfo).cast(),
            &mut count,
        )
    };
    if kr == 0 {
        let mb = (info.resident_size as f64 / (1024.0 * 1024.0) * 100.0).round() / 100.0;
        ProcessMemorySnapshot {
            working_set_mb: mb,
            private_working_set_mb: mb,
            private_bytes_mb: mb,
        }
    } else {
        ProcessMemorySnapshot {
            working_set_mb: 0.0,
            private_working_set_mb: 0.0,
            private_bytes_mb: 0.0,
        }
    }
}

#[cfg(target_os = "macos")]
pub fn query_process_tree_memory(_extra_root_pid: Option<u32>) -> ProcessMemorySnapshot {
    query_process_memory()
}

#[cfg(target_os = "macos")]
#[allow(dead_code)]
pub fn trim_working_set() {}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn query_process_memory() -> ProcessMemorySnapshot {
    ProcessMemorySnapshot {
        working_set_mb: 0.0,
        private_working_set_mb: 0.0,
        private_bytes_mb: 0.0,
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn query_process_tree_memory(_extra_root_pid: Option<u32>) -> ProcessMemorySnapshot {
    query_process_memory()
}

#[cfg(not(any(windows, target_os = "macos")))]
#[allow(dead_code)]
pub fn trim_working_set() {}

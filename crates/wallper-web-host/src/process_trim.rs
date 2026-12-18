use std::collections::HashSet;
use windows::Win32::{
    Foundation::{CloseHandle, HANDLE},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        ProcessStatus::K32EmptyWorkingSet,
        Threading::{
            GetCurrentProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
        },
    },
};

/// Trims working sets across `wallper-web-host.exe` and any descendant `msedgewebview2.exe`
/// processes when suspended/idle so background WebView2 memory settles cleanly below budget.
pub fn trim_process_tree_working_set() {
    unsafe {
        let _ = K32EmptyWorkingSet(GetCurrentProcess());

        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return;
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

        let root_pid = std::process::id();
        let mut targets: HashSet<u32> = HashSet::new();
        targets.insert(root_pid);

        let mut expanded = true;
        while expanded {
            expanded = false;
            for &(pid, ppid) in &entries {
                if targets.contains(&ppid) && targets.insert(pid) {
                    expanded = true;
                }
            }
        }

        for pid in targets {
            if pid == root_pid {
                continue;
            }
            if let Ok(proc_handle) =
                OpenProcess(PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
            {
                let _ = K32EmptyWorkingSet(proc_handle);
                let _ = CloseHandle(proc_handle);
            }
        }
    }
}

/// Checks if a given PID still exists cleanly using OpenProcess + SYNCHRONIZE wait(0).
pub fn is_pid_alive(pid: u32) -> bool {
    use windows::Win32::Foundation::WAIT_TIMEOUT;
    use windows::Win32::System::Threading::{PROCESS_SYNCHRONIZE, WaitForSingleObject};

    if pid == 0 {
        return true;
    }
    unsafe {
        match OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            Ok(h) => {
                let alive = WaitForSingleObject(h, 0) == WAIT_TIMEOUT;
                let _ = CloseHandle(h);
                alive
            }
            Err(_) => false,
        }
    }
}

#[allow(dead_code)]
fn _keep_handle_type(_h: HANDLE) {}

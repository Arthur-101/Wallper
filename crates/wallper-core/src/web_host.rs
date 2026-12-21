use crate::ipc_server::IpcServer;
use std::path::Path;
use std::process::{Child, Command};
use wallper_shared::ipc::WsBroadcast;

pub struct WebHostManager {
    child: Option<Child>,
    active_id: Option<String>,
}

impl WebHostManager {
    pub fn new() -> Self {
        Self {
            child: None,
            active_id: None,
        }
    }

    pub fn pid(&mut self) -> Option<u32> {
        if let Some(child) = self.child.as_mut() {
            if let Ok(Some(_)) = child.try_wait() {
                self.child = None;
                self.active_id = None;
                return None;
            }
            return Some(child.id());
        }
        None
    }

    pub fn start(
        &mut self,
        id: &str,
        dir: &Path,
        entry: &str,
        http_port: u16,
        ws_port: u16,
        ipc: &IpcServer,
    ) -> Result<(), String> {
        self.stop(ipc);

        let exe = std::env::current_exe()
            .map_err(|e| format!("Cannot resolve wallper-core path: {e}"))?;
        let web_exe = if cfg!(windows) {
            exe.with_file_name("wallper-web-host.exe")
        } else {
            exe.with_file_name("wallper-web-host")
        };
        if !web_exe.is_file() {
            return Err(format!(
                "{} not found at {}",
                if cfg!(windows) {
                    "wallper-web-host.exe"
                } else {
                    "wallper-web-host"
                },
                web_exe.display()
            ));
        }

        let mut cmd = Command::new(&web_exe);
        cmd.args([
            "--id",
            id,
            "--dir",
            &dir.to_string_lossy(),
            "--entry",
            entry,
            "--http-port",
            &http_port.to_string(),
            "--ws-port",
            &ws_port.to_string(),
            "--parent-pid",
            &std::process::id().to_string(),
        ]);

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let child = cmd
            .spawn()
            .map_err(|e| format!("Failed launching wallper-web-host: {e}"))?;
        self.child = Some(child);
        self.active_id = Some(id.to_string());
        Ok(())
    }

    pub fn stop(&mut self, ipc: &IpcServer) {
        if let Some(mut child) = self.child.take() {
            ipc.broadcast(&WsBroadcast::ControlShutdown);
            for _ in 0..8 {
                if let Ok(Some(_)) = child.try_wait() {
                    self.active_id = None;
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            let _ = child.kill();
            let _ = child.wait();
        }
        self.active_id = None;
    }
}

impl Drop for WebHostManager {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

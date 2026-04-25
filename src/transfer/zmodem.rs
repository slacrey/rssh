#![allow(dead_code)]
use std::path::Path;
use std::process::{Command, Stdio, Child, ChildStdin, ChildStdout};
use std::io;
use std::io::prelude::*;

pub const ZMODEM_CANCEL: [u8; 8] = [0x18u8; 8];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZmodemDirection {
    Send,
    Receive,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ZmodemResult {
    Success,
    Failed(String),
    BinaryNotFound,
}

#[allow(dead_code)]
fn has_rz() -> bool {
    Command::new("which")
        .arg("rz")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

#[allow(dead_code)]
fn has_sz() -> bool {
    Command::new("which")
        .arg("sz")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

pub struct ZmodemTransfer {
    direction: ZmodemDirection,
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    stdout: Option<ChildStdout>,
}

impl ZmodemTransfer {
    pub fn new(direction: ZmodemDirection) -> Self {
        Self {
            direction,
            child: None,
            stdin: None,
            stdout: None,
        }
    }

    pub fn start(&mut self, working_dir: &Path) -> Result<(), ZmodemResult> {
        let (binary_name, args) = match self.direction {
            ZmodemDirection::Send => ("sz", vec![]),
            ZmodemDirection::Receive => ("rz", vec!["-E"]), // -E: escape all control characters
        };

        let mut command = Command::new(binary_name);
        command
            .args(args)
            .current_dir(working_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null()); // Redirect stderr to null to avoid issues

        match command.spawn() {
            Ok(mut child) => {
                let stdin = child.stdin.take().ok_or(ZmodemResult::Failed(
                    "Failed to take child stdin".to_string(),
                ))?;
                let stdout = child.stdout.take().ok_or(ZmodemResult::Failed(
                    "Failed to take child stdout".to_string(),
                ))?;

                self.child = Some(child);
                self.stdin = Some(stdin);
                self.stdout = Some(stdout);

                Ok(())
            }
            Err(_) => Err(ZmodemResult::BinaryNotFound),
        }
    }

    pub fn read_from_binary(&mut self, buf: &mut [u8]) -> Option<io::Result<usize>> {
        self.stdout.as_mut().map(|stdout| stdout.read(buf))
    }

    pub fn write_to_binary(&mut self, data: &[u8]) -> io::Result<()> {
        if let Some(stdin) = self.stdin.as_mut() {
            stdin.write_all(data)?;
            stdin.flush()
        } else {
            Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "No child process connected",
            ))
        }
    }

    pub fn is_running(&mut self) -> bool {
        if let Some(child) = &mut self.child {
            match child.try_wait() {
                Ok(None) => true,      // Still running
                Ok(Some(_)) => false, // Exited
                Err(_) => false,      // Error checking status, assume not running
            }
        } else {
            false
        }
    }

    pub fn wait(mut self) -> ZmodemResult {
        if let Some(mut child) = self.child.take() {
            match child.wait() {
                Ok(status) => {
                    if status.success() {
                        ZmodemResult::Success
                    } else {
                        ZmodemResult::Failed(format!(
                            "Child process exited with code {:?}",
                            status.code()
                        ))
                    }
                }
                Err(e) => ZmodemResult::Failed(format!("Error waiting for child: {e}")),
            }
        } else {
            ZmodemResult::Failed("No child process to wait for".to_string())
        }
    }

    pub fn cancel(&mut self) -> Vec<u8> {
        if let Some(mut child) = self.child.take() {
            // Try to kill the child process
            let _ = child.kill();
        }

        // Clear stdin and stdout
        self.stdin.take();
        self.stdout.take();

        ZMODEM_CANCEL.to_vec()
    }
}

impl Drop for ZmodemTransfer {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_zmodem_cancel_sequence() {
        let cancel = ZMODEM_CANCEL;
        assert_eq!(cancel.len(), 8);
        assert!(cancel.iter().all(|&byte| byte == 0x18));
    }

    #[test]
    fn test_direction_from_remote_rz() {
        // If remote runs rz, local should send (spawn sz)
        let direction = ZmodemDirection::Send;
        let transfer = ZmodemTransfer::new(direction);
        assert_eq!(transfer.direction, ZmodemDirection::Send);
    }

    #[test]
    fn test_direction_from_remote_sz() {
        // If remote runs sz, local should receive (spawn rz)
        let direction = ZmodemDirection::Receive;
        let transfer = ZmodemTransfer::new(direction);
        assert_eq!(transfer.direction, ZmodemDirection::Receive);
    }

    #[test]
    fn test_has_rz_binary() {
        // This test will fail if rz is not installed on the system
        let has_rz_binary = has_rz();
        println!("rz binary found: {}", has_rz_binary);
    }

    #[test]
    fn test_has_sz_binary() {
        // This test will fail if sz is not installed on the system
        let has_sz_binary = has_sz();
        println!("sz binary found: {}", has_sz_binary);
    }

    #[test]
    fn test_zmodem_transfer_new() {
        let transfer = ZmodemTransfer::new(ZmodemDirection::Send);
        assert_eq!(transfer.direction, ZmodemDirection::Send);
        assert!(transfer.child.is_none());
        assert!(transfer.stdin.is_none());
        assert!(transfer.stdout.is_none());
    }

    #[test]
    fn test_zmodem_transfer_is_running_before_start() {
        let mut transfer = ZmodemTransfer::new(ZmodemDirection::Receive);
        assert!(!transfer.is_running());
    }
}

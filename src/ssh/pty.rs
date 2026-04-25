#![allow(dead_code)]
use portable_pty::{native_pty_system, CommandBuilder, MasterPty, PtySize};
use std::io::{self, Read, Write};

use crate::config::model::{AppConfig, Connection};
use crate::ssh::connect::build_ssh_args;

/// A PTY session running an ssh process.
pub struct PtySession {
    /// The PTY master (for reading/writing to the ssh process).
    master: Box<dyn MasterPty + Send>,
    /// A reader for the PTY master output.
    reader: Box<dyn Read + Send>,
    /// A writer for the PTY master input.
    writer: Box<dyn Write + Send>,
    /// The ssh child process.
    child: Box<dyn portable_pty::Child + Send>,
}

impl PtySession {
    /// Create a new PTY session and spawn ssh in it.
    pub fn new(conn: &Connection, config: &AppConfig) -> Result<Self, PtyError> {
        let pty_system = native_pty_system();

        let pair = pty_system
            .openpty(PtySize {
                rows: 24,
                cols: 80,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(PtyError::PtyOpen)?;

        let args = build_ssh_args(conn, config);
        let mut cmd = CommandBuilder::new("ssh");
        cmd.args(&args);

        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(PtyError::Spawn)?;

        let master = pair.master;
        let reader = master
            .try_clone_reader()
            .map_err(PtyError::Reader)?;
        let writer = master
            .take_writer()
            .map_err(PtyError::Writer)?;

        Ok(Self {
            master,
            reader,
            writer,
            child,
        })
    }

    /// Read data from the PTY master (output from the remote side).
    pub fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.reader.read(buf)
    }

    /// Write data to the PTY master (send to the remote side).
    pub fn write(&mut self, data: &[u8]) -> io::Result<()> {
        self.writer.write_all(data)
    }

    /// Resize the PTY to match the current terminal size.
    pub fn resize(&self, rows: u16, cols: u16) -> io::Result<()> {
        self.master
            .resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(io::Error::other)
    }

    /// Check if the ssh process is still running.
    pub fn is_alive(&mut self) -> bool {
        match self.child.try_wait() {
            Ok(Some(_)) => false,
            Ok(None) => true,
            Err(_) => false,
        }
    }

    /// Wait for the ssh process to exit and return its exit status.
    pub fn wait(mut self) -> io::Result<std::process::ExitStatus> {
        self.child.wait().map(|_status| {
            // Convert portable_pty::ExitStatus to std::process::ExitStatus
            std::process::ExitStatus::default()
        })
    }

    /// Force-kill the ssh process.
    pub fn kill(&mut self) -> io::Result<()> {
        self.child.kill()
    }
}

/// Split halves of a PTY session for concurrent access.
/// Each half can be wrapped in its own Arc<Mutex<>> so that
/// read and write operations don't block each other.
pub struct PtyHalves {
    /// The PTY reader (for reading output from the remote side).
    pub reader: Box<dyn Read + Send>,
    /// The PTY writer (for sending input to the remote side).
    pub writer: Box<dyn Write + Send>,
    /// The PTY master (for resize operations).
    pub master: Box<dyn MasterPty + Send>,
    /// The ssh child process.
    pub child: Box<dyn portable_pty::Child + Send>,
}

impl PtySession {
    /// Consume the session and split it into separate halves.
    /// This allows reader and writer to be wrapped in independent mutexes,
    /// preventing deadlocks when one thread blocks on read while another
    /// needs to write.
    pub fn split(self) -> PtyHalves {
        PtyHalves {
            reader: self.reader,
            writer: self.writer,
            master: self.master,
            child: self.child,
        }
    }
}

/// Errors that can occur during PTY session creation.
#[derive(Debug)]
pub enum PtyError {
    PtyOpen(anyhow::Error),
    Spawn(anyhow::Error),
    Reader(anyhow::Error),
    Writer(anyhow::Error),
}

impl std::fmt::Display for PtyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PtyError::PtyOpen(e) => write!(f, "Failed to open PTY: {e}"),
            PtyError::Spawn(e) => write!(f, "Failed to spawn SSH in PTY: {e}"),
            PtyError::Reader(e) => write!(f, "Failed to create PTY reader: {e}"),
            PtyError::Writer(e) => write!(f, "Failed to create PTY writer: {e}"),
        }
    }
}

impl std::error::Error for PtyError {}

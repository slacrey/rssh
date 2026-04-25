#![allow(dead_code)]
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::ssh::pty::{PtyHalves, PtySession};
use crate::transfer::detector::{ProtocolDetector, ProtocolKind, TrzszTransferKind};
use crate::transfer::progress::{self, TransferProgress};
use crate::transfer::trzsz::{TrzszDirection, TrzszRelay, TrzszState};
use crate::transfer::zmodem::{ZmodemDirection, ZmodemResult, ZmodemTransfer, ZMODEM_CANCEL};

/// Buffer size for PTY reads.
const READ_BUF_SIZE: usize = 4096;

/// Result of running the relay.
#[derive(Debug)]
pub enum RelayResult {
    /// SSH session ended normally
    Success,
    /// SSH session ended with an error
    Failed(String),
    /// Relay was terminated externally
    Terminated,
}

/// Run the data relay between the terminal and the PTY session.
///
/// This function:
/// 1. Spawns an output thread (PTY -> terminal, with protocol scanning)
/// 2. Spawns an input thread (terminal -> PTY)
/// 3. Monitors terminal resize events
/// 4. When a protocol is detected, switches to transfer mode
///
/// Blocks until the SSH session ends.
pub fn run_relay(pty: PtySession) -> RelayResult {
    let running = Arc::new(AtomicBool::new(true));

    // Get current terminal size and resize PTY
    if let Ok((cols, rows)) = crossterm::terminal::size() {
        let _ = pty.resize(rows, cols);
    }

    // Split PTY into separate reader/writer halves so they can be
    // wrapped in independent mutexes. This prevents the deadlock that
    // occurs when the output thread holds a lock during a blocking read
    // and the input thread needs to write.
    let PtyHalves {
        reader,
        writer,
        master,
        child,
    } = pty.split();

    let reader = Arc::new(Mutex::new(reader));
    let writer = Arc::new(Mutex::new(writer));
    let master = Arc::new(Mutex::new(master));
    let child = Arc::new(Mutex::new(child));

    // Resize watcher thread: monitors terminal size changes
    let resize_running = Arc::clone(&running);
    let resize_master = Arc::clone(&master);
    let resize_handle = thread::Builder::new()
        .name("rssh-resize".to_string())
        .spawn(move || {
            let mut last_size = crossterm::terminal::size().ok();
            while resize_running.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(250));
                let new_size = crossterm::terminal::size().ok();
                if new_size != last_size {
                    if let Some((cols, rows)) = new_size {
                        if let Ok(master) = resize_master.lock() {
                            let _ = master.resize(portable_pty::PtySize {
                                rows,
                                cols,
                                pixel_width: 0,
                                pixel_height: 0,
                            });
                        }
                    }
                    last_size = new_size;
                }
            }
        })
        .expect("Failed to spawn resize thread");

    // Output thread: PTY reader -> protocol scanner -> terminal stdout
    let output_running = Arc::clone(&running);
    let output_reader = Arc::clone(&reader);
    let output_writer = Arc::clone(&writer);
    let output_handle = thread::Builder::new()
        .name("rssh-output".to_string())
        .spawn(move || {
            let mut detector = ProtocolDetector::new();
            let mut stdout = io::stdout();
            let mut buf = [0u8; READ_BUF_SIZE];

            while output_running.load(Ordering::Relaxed) {
                let n = {
                    let mut reader_guard = match output_reader.lock() {
                        Ok(g) => g,
                        Err(_) => break,
                    };
                    match reader_guard.read(&mut buf) {
                        Ok(0) => {
                            // EOF - SSH session ended
                            drop(reader_guard);
                            output_running.store(false, Ordering::Relaxed);
                            break;
                        }
                        Ok(n) => n,
                        Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => {
                            drop(reader_guard);
                            thread::sleep(Duration::from_millis(10));
                            continue;
                        }
                        Err(_) => {
                            drop(reader_guard);
                            output_running.store(false, Ordering::Relaxed);
                            break;
                        }
                    }
                };

                let data = &buf[..n];

                // Scan for protocols before forwarding
                if let Some(result) = detector.scan(data) {
                    // Found a protocol header. Switch to transfer mode.
                    match result.kind {
                        ProtocolKind::Zmodem => {
                            let _ = stdout.write_all(data);
                            let _ = stdout.flush();
                            handle_zmodem_transfer(&output_reader, &output_writer, &mut stdout);
                            detector.reset();
                        }
                        ProtocolKind::Trzsz(kind) => {
                            let _ = stdout.write_all(data);
                            let _ = stdout.flush();
                            let direction = match kind {
                                TrzszTransferKind::Receive => TrzszDirection::Receive,
                                TrzszTransferKind::Send => TrzszDirection::Send,
                                TrzszTransferKind::Drag => TrzszDirection::Receive,
                            };
                            handle_trzsz_transfer(&output_reader, &output_writer, &mut stdout, direction);
                            detector.reset();
                        }
                    }
                } else {
                    // No protocol detected, forward all data to terminal
                    let _ = stdout.write_all(data);
                    let _ = stdout.flush();
                }
            }

            // Signal that output thread is done
            output_running.store(false, Ordering::Relaxed);
        })
        .expect("Failed to spawn output thread");

    // Input thread: terminal stdin -> PTY writer
    let input_running = Arc::clone(&running);
    let input_writer = Arc::clone(&writer);
    let input_handle = thread::Builder::new()
        .name("rssh-input".to_string())
        .spawn(move || {
            let mut stdin = io::stdin();
            let mut buf = [0u8; READ_BUF_SIZE];

            // Set stdin to raw mode for character-by-character input
            while input_running.load(Ordering::Relaxed) {
                match stdin.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        let data = &buf[..n];
                        if let Ok(mut writer_guard) = input_writer.lock() {
                            let _ = writer_guard.write_all(data);
                        }
                    }
                    Err(_) => break,
                }
            }
        })
        .expect("Failed to spawn input thread");

    // Wait for the session to end
    while running.load(Ordering::Relaxed) {
        // Check if PTY process is still alive
        if let Ok(mut child_guard) = child.lock() {
            match child_guard.try_wait() {
                Ok(Some(_)) => {
                    running.store(false, Ordering::Relaxed);
                    break;
                }
                Ok(None) => {} // Still running
                Err(_) => {
                    running.store(false, Ordering::Relaxed);
                    break;
                }
            }
        }
        thread::sleep(Duration::from_millis(100));
    }

    // Wait for threads to finish
    let _ = output_handle.join();
    let _ = input_handle.join();
    let _ = resize_handle.join();

    RelayResult::Success
}

/// Handle a ZMODEM transfer session.
/// Spawns local `rz` or `sz` and relays data between it and the PTY.
fn handle_zmodem_transfer(
    reader: &Arc<Mutex<Box<dyn Read + Send>>>,
    writer: &Arc<Mutex<Box<dyn Write + Send>>>,
    stdout: &mut io::Stdout,
) {
    let working_dir = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));

    // Default to Send direction (remote `rz` is the most common case)
    let direction = ZmodemDirection::Send;
    let mut transfer = ZmodemTransfer::new(direction);

    match transfer.start(&working_dir) {
        Ok(()) => {
            let mut buf = [0u8; READ_BUF_SIZE];
            let mut pty_buf = [0u8; READ_BUF_SIZE];

            loop {
                let mut activity = false;

                // Read from local rz/sz stdout -> write to PTY
                match transfer.read_from_binary(&mut buf) {
                    Some(Ok(0)) => {}
                    Some(Ok(n)) => {
                        if let Ok(mut writer_guard) = writer.lock() {
                            let _ = writer_guard.write_all(&buf[..n]);
                        }
                        activity = true;
                    }
                    Some(Err(_)) | None => break,
                }

                // Read from PTY -> write to local rz/sz stdin
                {
                    let read_result = {
                        match reader.lock() {
                            Ok(mut reader_guard) => reader_guard.read(&mut pty_buf),
                            Err(_) => break,
                        }
                    };
                    match read_result {
                        Ok(0) => break,
                        Ok(n) => {
                            if transfer.write_to_binary(&pty_buf[..n]).is_err() {
                                break;
                            }
                            activity = true;
                        }
                        Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => {}
                        Err(_) => break,
                    }
                }

                if !activity {
                    thread::sleep(Duration::from_millis(10));
                }

                if !transfer.is_running() {
                    break;
                }
            }

            let _ = progress::clear_progress(stdout);
        }
        Err(ZmodemResult::BinaryNotFound) => {
            let msg = "\r\n[rssh] rz/sz not found on local system. Install lrzsz to enable ZMODEM transfers.\r\n";
            let _ = stdout.write_all(msg.as_bytes());
            let _ = stdout.flush();

            // Send ZMODEM cancel to remote
            if let Ok(mut writer_guard) = writer.lock() {
                let _ = writer_guard.write_all(&ZMODEM_CANCEL);
            }
        }
        Err(e) => {
            let msg = format!("\r\n[rssh] ZMODEM transfer failed: {e:?}\r\n");
            let _ = stdout.write_all(msg.as_bytes());
            let _ = stdout.flush();

            // Send ZMODEM cancel to remote
            if let Ok(mut writer_guard) = writer.lock() {
                let _ = writer_guard.write_all(&ZMODEM_CANCEL);
            }
        }
    }
}

/// Handle a trzsz transfer session.
/// Performs handshake and relays data with escape encoding.
fn handle_trzsz_transfer(
    reader: &Arc<Mutex<Box<dyn Read + Send>>>,
    writer: &Arc<Mutex<Box<dyn Write + Send>>>,
    stdout: &mut io::Stdout,
    direction: TrzszDirection,
) {
    let mut relay = TrzszRelay::new(direction);

    // Send CLIENT HELLO handshake
    let hello = relay.start_handshake();
    if let Ok(mut writer_guard) = writer.lock() {
        let _ = writer_guard.write_all(&hello);
    }

    let mut buf = [0u8; READ_BUF_SIZE];
    let mut progress = TransferProgress::new("trz/tsz", "transferring...".to_string());
    let mut bytes_transferred: u64 = 0;

    // Read and process data until transfer completes
    loop {
        let read_result = {
            match reader.lock() {
                Ok(mut reader_guard) => reader_guard.read(&mut buf),
                Err(_) => break,
            }
        };

        match read_result {
            Ok(0) => break,
            Ok(n) => {
                let data = &buf[..n];

                match relay.decode_server_data(data) {
                    Ok(decoded) => {
                        bytes_transferred += decoded.len() as u64;
                        progress.transferred = bytes_transferred;

                        // Forward decoded data to terminal
                        let _ = stdout.write_all(&decoded);
                        let _ = stdout.flush();

                        let _ = progress::draw_progress(stdout, &progress);
                    }
                    Err(e) => {
                        let msg = format!("\r\n[rssh] trzsz decode error: {e}\r\n");
                        let _ = stdout.write_all(msg.as_bytes());
                        let _ = stdout.flush();
                        break;
                    }
                }

                if relay.state() == TrzszState::Done {
                    break;
                }
            }
            Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(_) => break,
        }
    }

    let _ = progress::clear_progress(stdout);
}

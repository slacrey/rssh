use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::ssh::pty::PtySession;
use crate::transfer::detector::{DetectionResult, ProtocolDetector, ProtocolKind, TrzszTransferKind};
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

    // Wrap PTY in Arc<Mutex> so both threads can access it
    let pty = Arc::new(Mutex::new(pty));

    // Resize watcher thread: monitors terminal size changes
    let resize_running = Arc::clone(&running);
    let resize_pty = Arc::clone(&pty);
    let resize_handle = thread::Builder::new()
        .name("rssh-resize".to_string())
        .spawn(move || {
            let mut last_size = crossterm::terminal::size().ok();
            while resize_running.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(250));
                let new_size = crossterm::terminal::size().ok();
                if new_size != last_size {
                    if let Some((cols, rows)) = new_size {
                        if let Ok(mut pty) = resize_pty.lock() {
                            let _ = pty.resize(rows, cols);
                        }
                    }
                    last_size = new_size;
                }
            }
        })
        .expect("Failed to spawn resize thread");

    // Output thread: PTY master -> protocol scanner -> terminal stdout
    let output_running = Arc::clone(&running);
    let output_pty = Arc::clone(&pty);
    let output_handle = thread::Builder::new()
        .name("rssh-output".to_string())
        .spawn(move || {
            let mut detector = ProtocolDetector::new();
            let mut stdout = io::stdout();
            let mut buf = [0u8; READ_BUF_SIZE];
            let mut in_transfer = false;

            while output_running.load(Ordering::Relaxed) {
                let mut pty_guard = match output_pty.lock() {
                    Ok(g) => g,
                    Err(_) => break,
                };

                let n = match pty_guard.read(&mut buf) {
                    Ok(0) => {
                        // EOF - SSH session ended
                        drop(pty_guard);
                        output_running.store(false, Ordering::Relaxed);
                        break;
                    }
                    Ok(n) => n,
                    Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => {
                        drop(pty_guard);
                        thread::sleep(Duration::from_millis(10));
                        continue;
                    }
                    Err(_) => {
                        drop(pty_guard);
                        output_running.store(false, Ordering::Relaxed);
                        break;
                    }
                };
                drop(pty_guard);

                let data = &buf[..n];

                if in_transfer {
                    // During transfer, forward data directly (transfer handler is managing)
                    let _ = stdout.write_all(data);
                    let _ = stdout.flush();
                    continue;
                }

                // Scan for protocols before forwarding
                if let Some(result) = detector.scan(data) {
                    // Found a protocol header.
                    // Forward data that came before the detected header.
                    // The detector's `consumed` counts bytes from its internal buffer,
                    // which may include bytes from previous reads.
                    // Forward only the non-consumed portion of this read.
                    let forward_len = n.saturating_sub(
                        result.consumed.saturating_sub(n.min(result.consumed))
                    );
                    // Simple approach: forward nothing extra, the detector already
                    // consumed the header bytes from its buffer.
                    // Just forward data that doesn't overlap with what the detector consumed.

                    // Switch to transfer mode
                    in_transfer = true;

                    match result.kind {
                        ProtocolKind::Zmodem => {
                            let _ = stdout.write_all(data);
                            let _ = stdout.flush();
                            handle_zmodem_transfer(&output_pty, &mut stdout);
                            in_transfer = false;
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
                            handle_trzsz_transfer(&output_pty, &mut stdout, direction);
                            in_transfer = false;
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

    // Input thread: terminal stdin -> PTY master
    let input_running = Arc::clone(&running);
    let input_pty = Arc::clone(&pty);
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
                        if let Ok(mut pty) = input_pty.lock() {
                            let _ = pty.write(data);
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
        if let Ok(mut pty) = pty.lock() {
            if !pty.is_alive() {
                running.store(false, Ordering::Relaxed);
                break;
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
    pty: &Arc<Mutex<PtySession>>,
    stdout: &mut io::Stdout,
) {
    let working_dir = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));

    // Default to Send direction (remote `rz` is the most common case)
    let direction = ZmodemDirection::Send;
    let mut transfer = ZmodemTransfer::new(direction);

    match transfer.start(&working_dir) {
        Ok(()) => {
            let mut progress = TransferProgress::new("rz/sz", "transferring...".to_string());
            let mut buf = [0u8; READ_BUF_SIZE];
            let mut pty_buf = [0u8; READ_BUF_SIZE];

            loop {
                let mut activity = false;

                // Read from local rz/sz stdout -> write to PTY
                match transfer.read_from_binary(&mut buf) {
                    Some(Ok(0)) => {}
                    Some(Ok(n)) => {
                        if let Ok(mut pty_guard) = pty.lock() {
                            let _ = pty_guard.write(&buf[..n]);
                        }
                        activity = true;
                    }
                    Some(Err(_)) | None => break,
                }

                // Read from PTY -> write to local rz/sz stdin
                {
                    let read_result = {
                        match pty.lock() {
                            Ok(mut pty_guard) => pty_guard.read(&mut pty_buf),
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
            if let Ok(mut pty_guard) = pty.lock() {
                let _ = pty_guard.write(&ZMODEM_CANCEL);
            }
        }
        Err(e) => {
            let msg = format!("\r\n[rssh] ZMODEM transfer failed: {:?}\r\n", e);
            let _ = stdout.write_all(msg.as_bytes());
            let _ = stdout.flush();

            // Send ZMODEM cancel to remote
            if let Ok(mut pty_guard) = pty.lock() {
                let _ = pty_guard.write(&ZMODEM_CANCEL);
            }
        }
    }
}

/// Handle a trzsz transfer session.
/// Performs handshake and relays data with escape encoding.
fn handle_trzsz_transfer(
    pty: &Arc<Mutex<PtySession>>,
    stdout: &mut io::Stdout,
    direction: TrzszDirection,
) {
    let mut relay = TrzszRelay::new(direction);

    // Send CLIENT HELLO handshake
    let hello = relay.start_handshake();
    if let Ok(mut pty_guard) = pty.lock() {
        let _ = pty_guard.write(&hello);
    }

    let mut buf = [0u8; READ_BUF_SIZE];
    let mut progress = TransferProgress::new("trz/tsz", "transferring...".to_string());
    let mut bytes_transferred: u64 = 0;

    // Read and process data until transfer completes
    loop {
        let read_result = {
            match pty.lock() {
                Ok(mut pty_guard) => pty_guard.read(&mut buf),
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
                        let msg = format!("\r\n[rssh] trzsz decode error: {}\r\n", e);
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

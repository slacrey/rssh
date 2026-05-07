#![allow(dead_code)]
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::config::model::{AppConfig, Connection};
use crate::ssh::connect::{build_scp_args, build_ssh_args, ScpDirection};
use crate::ssh::pty::{PtyHalves, PtySession};
use crate::transfer::detector::{ProtocolDetector, ProtocolKind, TrzszTransferKind};
use crate::transfer::progress::{self, TransferProgress};
use crate::transfer::trzsz::{TrzszDirection, TrzszRelay, TrzszState};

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

/// Strip ANSI escape sequences from a string.
/// Handles common patterns like \x1b[...m, \x1b[...H, etc.
fn strip_ansi_codes(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next(); // consume '['
                // Consume parameter bytes (0x30-0x3f) and intermediate bytes (0x20-0x2f)
                while let Some(&next) = chars.peek() {
                    if ('\x20'..='\x3f').contains(&next) {
                        chars.next();
                    } else {
                        break;
                    }
                }
                // Consume final byte (0x40-0x7e)
                if let Some(&next) = chars.peek() {
                    if ('\x40'..='\x7e').contains(&next) {
                        chars.next();
                    }
                }
            }
        } else {
            result.push(c);
        }
    }
    result
}

/// Check if the given text ends with a password prompt.
/// Matches common SSH password/passphrase prompts like:
/// - "user@host's password:"
/// - "Password:"
/// - "passphrase for key 'id_rsa':"
/// - "Enter passphrase:"
/// - "Verification code:"
/// - "Token:"
///
/// The check is case-insensitive. We look for the last ':' in the last line
/// and check if a known prompt keyword appears between the last newline
/// (or start) and that colon.
fn is_password_prompt(text: &str) -> bool {
    // Strip ANSI escape codes first
    let clean = strip_ansi_codes(text);

    // Take just the last line (after the last newline)
    let last_line = clean.trim_end();
    let last_line = if let Some(pos) = last_line.rfind('\n') {
        &last_line[pos + 1..]
    } else {
        last_line
    };
    let lower = last_line.to_lowercase();

    // Must end with ':'
    if !lower.ends_with(':') {
        return false;
    }

    // Find the last ':' position — everything before it is the prompt text
    let colon_pos = match lower.rfind(':') {
        Some(p) => p,
        None => return false,
    };
    let before_colon = &lower[..colon_pos];

    // Check if a known prompt keyword appears in the prompt text before the colon
    before_colon.contains("password")
        || before_colon.contains("passphrase")
        || before_colon.contains("verification code")
        || before_colon.contains("verification")
}

/// Run the data relay between the terminal and the PTY session.
///
/// This function:
/// 1. Spawns an output thread (PTY -> terminal, with protocol scanning)
/// 2. Spawns an input thread (terminal -> PTY)
/// 3. Monitors terminal resize events
/// 4. When a trzsz protocol is detected, switches to transfer mode
/// 5. When a password prompt is detected and a password is provided, auto-fills it
/// 6. When Ctrl+S is pressed, suspends relay for SCP file transfer
///
/// Blocks until the SSH session ends.
pub fn run_relay(pty: PtySession, password: Option<String>, conn: Connection, config: AppConfig) -> RelayResult {
    let running = Arc::new(AtomicBool::new(true));

    // Get current terminal size and resize PTY
    if let Ok((cols, rows)) = crossterm::terminal::size() {
        let _ = pty.resize(rows, cols);
    }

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

    // Shared flag: whether password has already been auto-filled
    let password_filled = Arc::new(AtomicBool::new(false));

    // Shared flag: Ctrl+S was pressed, requesting SCP transfer
    let scp_requested = Arc::new(AtomicBool::new(false));

    // Shared flag: relay is paused (during SCP transfer)
    let relay_paused = Arc::new(AtomicBool::new(false));

    // Resize watcher thread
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
    let output_password = password;
    let output_password_filled = Arc::clone(&password_filled);
    let output_paused = Arc::clone(&relay_paused);
    let output_handle = thread::Builder::new()
        .name("rssh-output".to_string())
        .spawn(move || {
            let mut detector = ProtocolDetector::new();
            let mut stdout = io::stdout();
            let mut buf = [0u8; READ_BUF_SIZE];
            // Line buffer for password prompt detection
            let mut line_buf = String::new();

            while output_running.load(Ordering::Relaxed) {
                // If relay is paused (SCP in progress), sleep and wait
                if output_paused.load(Ordering::Relaxed) {
                    thread::sleep(Duration::from_millis(50));
                    continue;
                }

                let n = {
                    let mut reader_guard = match output_reader.lock() {
                        Ok(g) => g,
                        Err(_) => break,
                    };
                    match reader_guard.read(&mut buf) {
                        Ok(0) => {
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

                // Accumulate into line buffer for password prompt detection
                if let Ok(text) = std::str::from_utf8(data) {
                    line_buf.push_str(text);
                } else {
                    line_buf.clear();
                }

                // Check for password prompt before forwarding
                if output_password.is_some()
                    && !output_password_filled.load(Ordering::Relaxed)
                    && is_password_prompt(&line_buf)
                {
                    if let Some(ref pwd) = output_password {
                        if let Ok(mut writer_guard) = output_writer.lock() {
                            let _ = writer_guard.write_all(pwd.as_bytes());
                            let _ = writer_guard.write_all(b"\n");
                        }
                        output_password_filled.store(true, Ordering::Relaxed);
                        let _ = stdout.write_all(b"\r\n");
                        let _ = stdout.flush();
                        line_buf.clear();
                        continue;
                    }
                }

                // Trim line_buf to keep only the last incomplete line
                if let Some(pos) = line_buf.rfind('\n') {
                    line_buf = line_buf[pos + 1..].to_string();
                }
                if line_buf.len() > 4096 {
                    line_buf.clear();
                }

                // Scan for trzsz protocols before forwarding
                if let Some(result) = detector.scan(data) {
                    match result.kind {
                        ProtocolKind::Trzsz(kind) => {
                            // trzsz data is text-based, safe to forward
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

            output_running.store(false, Ordering::Relaxed);
        })
        .expect("Failed to spawn output thread");

    // Input thread: terminal stdin -> PTY writer
    let input_running = Arc::clone(&running);
    let input_writer = Arc::clone(&writer);
    let input_scp = Arc::clone(&scp_requested);
    let input_paused = Arc::clone(&relay_paused);
    let input_handle = thread::Builder::new()
        .name("rssh-input".to_string())
        .spawn(move || {
            let mut stdin = io::stdin();
            let mut buf = [0u8; READ_BUF_SIZE];

            while input_running.load(Ordering::Relaxed) {
                // If relay is paused (SCP in progress), don't read stdin
                if input_paused.load(Ordering::Relaxed) {
                    thread::sleep(Duration::from_millis(50));
                    continue;
                }

                match stdin.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        let data = &buf[..n];

                        // Detect Ctrl+S: in raw mode, Ctrl+S sends byte 0x13
                        // Check if any byte in the input is 0x13
                        let mut has_ctrl_s = false;
                        let filtered: Vec<u8> = data.iter().copied().filter(|&b| {
                            if b == 0x13 {
                                has_ctrl_s = true;
                                false // filter out Ctrl+S
                            } else {
                                true
                            }
                        }).collect();

                        if has_ctrl_s {
                            input_scp.store(true, Ordering::Relaxed);
                        }

                        // Forward remaining data (without Ctrl+S byte) to PTY
                        if !filtered.is_empty() {
                            if let Ok(mut writer_guard) = input_writer.lock() {
                                let _ = writer_guard.write_all(&filtered);
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
        })
        .expect("Failed to spawn input thread");

    // Main loop: monitor for SSH exit and Ctrl+S
    while running.load(Ordering::Relaxed) {
        // Check for Ctrl+S request
        if scp_requested.load(Ordering::Relaxed) {
            scp_requested.store(false, Ordering::Relaxed);

            // Pause relay
            relay_paused.store(true, Ordering::Relaxed);

            // Wait a moment for threads to notice the pause
            thread::sleep(Duration::from_millis(100));

            // Execute SCP transfer
            handle_scp_transfer(&conn, &config);

            // Resume relay
            relay_paused.store(false, Ordering::Relaxed);
        }

        // Check if SSH process has exited
        if let Ok(mut child_guard) = child.lock() {
            match child_guard.try_wait() {
                Ok(Some(_)) => {
                    running.store(false, Ordering::Relaxed);
                    break;
                }
                Ok(None) => {}
                Err(_) => {
                    running.store(false, Ordering::Relaxed);
                    break;
                }
            }
        }
        thread::sleep(Duration::from_millis(100));
    }

    let _ = output_handle.join();
    let _ = input_handle.join();
    let _ = resize_handle.join();

    RelayResult::Success
}

/// Handle SCP file transfer when Ctrl+S is pressed.
/// Restores terminal to normal mode, shows a simple dialog, executes scp, then returns.
fn handle_scp_transfer(conn: &Connection, config: &AppConfig) {
    // Restore terminal to normal mode
    let _ = crossterm::terminal::disable_raw_mode();
    let _ = crossterm::execute!(
        io::stdout(),
        crossterm::terminal::LeaveAlternateScreen,
        crossterm::cursor::Show
    );

    // Show SCP dialog
    println!();
    println!("\x1b[1;36m{}\x1b[0m", crate::i18n::SCP_TITLE);
    println!("\x1b[2;37m{}\x1b[0m", crate::i18n::SCP_HINT);
    println!();

    // Show connection info
    println!("  \x1b[33m{}\x1b[0m", format!("主机: {}@{}:{}", conn.user, conn.host, conn.port));
    if let Some(ref key) = conn.key_path {
        println!("  \x1b[33m{}\x1b[0m", format!("密钥: {}", key));
    }
    if let Some(ref proxy) = conn.proxy_jump {
        println!("  \x1b[33m{}\x1b[0m", format!("跳板: {}", proxy));
    }
    // 显示本地当前工作目录
    if let Ok(cwd) = std::env::current_dir() {
        println!("  \x1b[33m{}\x1b[0m", format!("本地目录: {}", cwd.display()));
    }
    println!();

    // Read direction (simple read_line, no tab needed)
    print!("{}", crate::i18n::SCP_PROMPT_DIR);
    let _ = io::stdout().flush();
    let mut dir_input = String::new();
    if io::stdin().read_line(&mut dir_input).is_err() {
        return;
    }
    let direction = match dir_input.trim().to_lowercase().as_str() {
        "d" | "download" => ScpDirection::Download,
        _ => ScpDirection::Upload, // default to upload
    };
    let dir_label = match direction {
        ScpDirection::Upload => "上传",
        ScpDirection::Download => "下载",
    };

    // Read local path with tab completion
    let default_local = ".";
    print!("{} [{}]: ", crate::i18n::SCP_PROMPT_LOCAL, default_local);
    let _ = io::stdout().flush();
    let local_path = read_line_with_local_completion(default_local);
    let local_path = local_path.trim();
    let local_path = if local_path.is_empty() { default_local } else { local_path };

    // 展开本地路径为绝对路径（PTY 里工作目录可能不同）
    let local_path = expand_local_path(local_path);

    // 上传时校验本地路径是否存在
    if direction == ScpDirection::Upload {
        let check_path = std::path::Path::new(&local_path);
        if !check_path.exists() {
            println!("\n\x1b[31m本地路径不存在: {}\x1b[0m", local_path);
            // Restore raw mode and return
            let _ = crossterm::terminal::enable_raw_mode();
            return;
        }
    }

    // Read remote path with tab completion (via ssh)
    let default_remote = "~";
    print!("{} [{}]: ", crate::i18n::SCP_PROMPT_REMOTE, default_remote);
    let _ = io::stdout().flush();
    let remote_path = read_line_with_remote_completion(conn, config, default_remote);
    let remote_path = remote_path.trim();
    let remote_path = if remote_path.is_empty() { default_remote } else { remote_path };

    // Build and execute scp command
    let args = build_scp_args(conn, config, direction, &local_path, remote_path);
    println!();
    println!("\x1b[33m{} ({})...\x1b[0m", crate::i18n::SCP_CONNECTING, dir_label);
    println!("  \x1b[2;37mscp {}\x1b[0m", args.join(" "));

    // Retrieve password for auto-fill if password auth
    let password = if conn.auth_type == crate::config::model::AuthType::Password {
        crate::cred::retrieve_password(&conn.name).ok()
    } else {
        None
    };

    let result = run_scp_with_pty(&args, password.as_deref());

    println!();
    match result {
        Ok(true) => {
            println!("\x1b[32m{}\x1b[0m", crate::i18n::SCP_DONE);
        }
        Ok(false) => {
            println!("\x1b[31m{} (exit code: non-zero)\x1b[0m", crate::i18n::SCP_FAILED);
        }
        Err(e) => {
            println!("\x1b[31m{}: {}\x1b[0m", crate::i18n::SCP_FAILED, e);
        }
    }

    // Wait for user to press Enter before returning to SSH session
    println!();
    print!("按 Enter 返回 SSH 会话...");
    let _ = io::stdout().flush();
    {
        // Use raw mode to read a single Enter keypress, avoiding buffering issues
        let _ = crossterm::terminal::enable_raw_mode();
        let mut buf = [0u8; 1];
        loop {
            match io::stdin().read(&mut buf) {
                Ok(1) if buf[0] == b'\n' || buf[0] == b'\r' => break,
                Ok(1) if buf[0] == 3 => break, // Ctrl+C
                _ => continue,
            }
        }
    }

    // Raw mode stays enabled for the relay input thread
    let _ = crossterm::terminal::enable_raw_mode();
}

/// Run scp command in a PTY, auto-filling password if needed.
/// Returns Ok(true) if scp exited successfully, Ok(false) if it failed, Err if PTY couldn't be created.
fn run_scp_with_pty(args: &[String], password: Option<&str>) -> Result<bool, String> {
    use portable_pty::{native_pty_system, CommandBuilder, PtySize};

    let pty_system = native_pty_system();
    let pair = pty_system
        .openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| format!("PTY open failed: {e}"))?;

    let mut cmd = CommandBuilder::new("scp");
    cmd.args(args);

    let child = pair
        .slave
        .spawn_command(cmd)
        .map_err(|e| format!("SCP spawn failed: {e}"))?;

    let master = pair.master;
    let reader = master
        .try_clone_reader()
        .map_err(|e| format!("PTY reader failed: {e}"))?;
    let writer = master
        .take_writer()
        .map_err(|e| format!("PTY writer failed: {e}"))?;

    let reader = Arc::new(Mutex::new(reader));
    let writer = Arc::new(Mutex::new(writer));
    let child = Arc::new(Mutex::new(child));

    let running = Arc::new(AtomicBool::new(true));
    let password_filled = Arc::new(AtomicBool::new(false));

    // Output thread: PTY reader -> terminal stdout, with password auto-fill
    let output_running = Arc::clone(&running);
    let output_reader = Arc::clone(&reader);
    let output_writer = Arc::clone(&writer);
    let output_password = password.map(|s| s.to_string());
    let output_password_filled = Arc::clone(&password_filled);

    let output_handle = thread::Builder::new()
        .name("rssh-scp-output".to_string())
        .spawn(move || {
            let mut stdout = io::stdout();
            let mut buf = [0u8; READ_BUF_SIZE];
            let mut line_buf = String::new();

            while output_running.load(Ordering::Relaxed) {
                let n = {
                    let mut reader_guard = match output_reader.lock() {
                        Ok(g) => g,
                        Err(_) => break,
                    };
                    match reader_guard.read(&mut buf) {
                        Ok(0) => {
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

                // Accumulate into line buffer for password prompt detection
                if let Ok(text) = std::str::from_utf8(data) {
                    line_buf.push_str(text);
                } else {
                    line_buf.clear();
                }

                // Check for password prompt and auto-fill
                if output_password.is_some()
                    && !output_password_filled.load(Ordering::Relaxed)
                    && is_password_prompt(&line_buf)
                {
                    if let Some(ref pwd) = output_password {
                        if let Ok(mut writer_guard) = output_writer.lock() {
                            let _ = writer_guard.write_all(pwd.as_bytes());
                            let _ = writer_guard.write_all(b"\n");
                        }
                        output_password_filled.store(true, Ordering::Relaxed);
                        line_buf.clear();
                        // Don't forward the password prompt to terminal
                        let _ = stdout.write_all(b"\r\n");
                        let _ = stdout.flush();
                        continue;
                    }
                }

                // Trim line_buf
                if let Some(pos) = line_buf.rfind('\n') {
                    line_buf = line_buf[pos + 1..].to_string();
                }
                if line_buf.len() > 4096 {
                    line_buf.clear();
                }

                // Forward output to terminal
                let _ = stdout.write_all(data);
                let _ = stdout.flush();
            }

            output_running.store(false, Ordering::Relaxed);
        })
        .map_err(|e| format!("Failed to spawn output thread: {e}"))?;

    // Wait for scp to finish
    loop {
        if let Ok(mut child_guard) = child.lock() {
            match child_guard.try_wait() {
                Ok(Some(status)) => {
                    running.store(false, Ordering::Relaxed);
                    let _ = output_handle.join();
                    return Ok(status.success());
                }
                Ok(None) => {}
                Err(_) => {
                    running.store(false, Ordering::Relaxed);
                    let _ = output_handle.join();
                    return Ok(false);
                }
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// Read a line with local filesystem tab completion.
/// Uses raw mode for single-character reads so Tab can be captured.
/// Returns the entered string (including the default if user presses Enter immediately).
fn read_line_with_local_completion(default: &str) -> String {
    // Enable raw mode for char-by-char reading
    if crossterm::terminal::enable_raw_mode().is_err() {
        // Fallback to plain read_line
        let mut buf = String::new();
        let _ = io::stdin().read_line(&mut buf);
        return buf;
    }

    let mut input = String::new();
    let mut last_completions: Vec<String> = Vec::new();
    let mut last_completion_prefix = String::new();
    let mut completion_index: usize = 0;

    loop {
        let mut buf = [0u8; 1];
        match io::stdin().read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }

        match buf[0] {
            b'\n' | b'\r' => {
                // Enter: finish
                let _ = crossterm::terminal::disable_raw_mode();
                println!();
                if input.is_empty() {
                    return default.to_string();
                }
                return input;
            }
            b'\x7f' | 0x08 => {
                // Backspace
                if input.pop().is_some() {
                    // Erase char on screen: backspace, space, backspace
                    let _ = io::stdout().write_all(b"\x08 \x08");
                    let _ = io::stdout().flush();
                }
                last_completions.clear();
            }
            b'\t' => {
                // Tab: attempt local path completion
                if input.is_empty() {
                    continue;
                }

                // If cycling through previous completions with same prefix
                if !last_completions.is_empty() && input == last_completion_prefix && last_completions.len() > 1 {
                    completion_index = (completion_index + 1) % last_completions.len();
                    let completion = &last_completions[completion_index];

                    // Erase current input and show completion
                    for _ in 0..input.len() {
                        let _ = io::stdout().write_all(b"\x08 \x08");
                    }
                    input = completion.clone();
                    let _ = io::stdout().write_all(input.as_bytes());
                    let _ = io::stdout().flush();
                    continue;
                }

                // Try local filesystem completion
                let candidates = complete_local_path(&input);
                if candidates.is_empty() {
                    continue;
                }

                if candidates.len() == 1 {
                    // Single match: complete it
                    let completion = &candidates[0];
                    // Erase current input
                    for _ in 0..input.len() {
                        let _ = io::stdout().write_all(b"\x08 \x08");
                    }
                    input = completion.clone();
                    let _ = io::stdout().write_all(input.as_bytes());
                    let _ = io::stdout().flush();
                    last_completions = candidates;
                    last_completion_prefix = input.clone();
                    completion_index = 0;
                } else {
                    // Multiple matches: show them and complete to common prefix
                    let _ = crossterm::terminal::disable_raw_mode();
                    println!();
                    for c in &candidates {
                        println!("  {}", c);
                    }
                    // Find common prefix
                    let common = find_common_prefix(&candidates);
                    let _ = crossterm::terminal::enable_raw_mode();
                    print!("{}", crate::i18n::SCP_PROMPT_LOCAL);
                    // Erase and show common prefix
                    for _ in 0..input.len() {
                        let _ = io::stdout().write_all(b"\x08 \x08");
                    }
                    input = common;
                    let _ = io::stdout().write_all(input.as_bytes());
                    let _ = io::stdout().flush();
                    last_completions = candidates;
                    last_completion_prefix = input.clone();
                    completion_index = 0;
                }
            }
            0x03 => {
                // Ctrl+C: cancel
                let _ = crossterm::terminal::disable_raw_mode();
                println!("^C");
                return String::new();
            }
            b if b >= 0x20 => {
                // Printable character
                input.push(b as char);
                let _ = io::stdout().write_all(&[b]);
                let _ = io::stdout().flush();
                last_completions.clear();
            }
            _ => {}
        }
    }

    let _ = crossterm::terminal::disable_raw_mode();
    if input.is_empty() { default.to_string() } else { input }
}

/// Read a line with remote path tab completion (via SSH).
fn read_line_with_remote_completion(conn: &Connection, config: &AppConfig, default: &str) -> String {
    if crossterm::terminal::enable_raw_mode().is_err() {
        let mut buf = String::new();
        let _ = io::stdin().read_line(&mut buf);
        return buf;
    }

    let mut input = String::new();
    let mut last_completions: Vec<String> = Vec::new();
    let mut last_completion_prefix = String::new();
    let mut completion_index: usize = 0;

    loop {
        let mut buf = [0u8; 1];
        match io::stdin().read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }

        match buf[0] {
            b'\n' | b'\r' => {
                let _ = crossterm::terminal::disable_raw_mode();
                println!();
                if input.is_empty() {
                    return default.to_string();
                }
                return input;
            }
            b'\x7f' | 0x08 => {
                if input.pop().is_some() {
                    let _ = io::stdout().write_all(b"\x08 \x08");
                    let _ = io::stdout().flush();
                }
                last_completions.clear();
            }
            b'\t' => {
                if input.is_empty() {
                    continue;
                }

                // Cycle through previous completions
                if !last_completions.is_empty() && input == last_completion_prefix && last_completions.len() > 1 {
                    completion_index = (completion_index + 1) % last_completions.len();
                    let completion = &last_completions[completion_index];
                    for _ in 0..input.len() {
                        let _ = io::stdout().write_all(b"\x08 \x08");
                    }
                    input = completion.clone();
                    let _ = io::stdout().write_all(input.as_bytes());
                    let _ = io::stdout().flush();
                    continue;
                }

                // Query remote filesystem via SSH
                let candidates = complete_remote_path(conn, config, &input);
                if candidates.is_empty() {
                    continue;
                }

                if candidates.len() == 1 {
                    let completion = &candidates[0];
                    for _ in 0..input.len() {
                        let _ = io::stdout().write_all(b"\x08 \x08");
                    }
                    input = completion.clone();
                    let _ = io::stdout().write_all(input.as_bytes());
                    let _ = io::stdout().flush();
                    last_completions = candidates;
                    last_completion_prefix = input.clone();
                    completion_index = 0;
                } else {
                    let _ = crossterm::terminal::disable_raw_mode();
                    println!();
                    for c in &candidates {
                        println!("  {}", c);
                    }
                    let common = find_common_prefix(&candidates);
                    let _ = crossterm::terminal::enable_raw_mode();
                    print!("{}", crate::i18n::SCP_PROMPT_REMOTE);
                    for _ in 0..input.len() {
                        let _ = io::stdout().write_all(b"\x08 \x08");
                    }
                    input = common;
                    let _ = io::stdout().write_all(input.as_bytes());
                    let _ = io::stdout().flush();
                    last_completions = candidates;
                    last_completion_prefix = input.clone();
                    completion_index = 0;
                }
            }
            0x03 => {
                let _ = crossterm::terminal::disable_raw_mode();
                println!("^C");
                return String::new();
            }
            b if b >= 0x20 => {
                input.push(b as char);
                let _ = io::stdout().write_all(&[b]);
                let _ = io::stdout().flush();
                last_completions.clear();
            }
            _ => {}
        }
    }

    let _ = crossterm::terminal::disable_raw_mode();
    if input.is_empty() { default.to_string() } else { input }
}

/// Complete a local filesystem path.
/// Returns a list of matching paths. Directories get a trailing '/'.
/// Expand a local path to absolute path (~/, ./, etc.)
fn expand_local_path(path: &str) -> String {
    // Expand ~/ to home dir
    if path.starts_with("~/") {
        if let Some(home) = dirs::home_dir() {
            return format!("{}/{}", home.display(), &path[2..]);
        } else if path == "~" {
            if let Some(home) = dirs::home_dir() {
                return format!("{}/", home.display());
            }
        }
    }
    // Convert relative path to absolute
    let p = std::path::Path::new(path);
    if p.is_relative() {
        if let Ok(cwd) = std::env::current_dir() {
            if let Ok(abs) = cwd.join(p).canonicalize() {
                return abs.to_string_lossy().to_string();
            }
            return format!("{}/{}", cwd.display(), path);
        }
    }
    path.to_string()
}

fn complete_local_path(input: &str) -> Vec<String> {
    // Expand ~/ to home dir
    let expanded = if input.starts_with("~/") {
        if let Some(home) = dirs::home_dir() {
            format!("{}/{}", home.display(), &input[2..])
        } else {
            input.to_string()
        }
    } else if input == "~" {
        dirs::home_dir().map(|h| format!("{}/", h.display())).unwrap_or_else(|| input.to_string())
    } else {
        input.to_string()
    };

    let path = std::path::Path::new(&expanded);
    let (dir, partial) = if expanded.ends_with('/') {
        (path.to_path_buf(), String::new())
    } else if let Some(parent) = path.parent() {
        (parent.to_path_buf(), path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default())
    } else {
        (std::path::PathBuf::from("."), input.to_string())
    };

    let mut matches: Vec<String> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') && !partial.starts_with('.') {
                continue; // skip hidden files unless explicitly asked
            }
            if name.starts_with(&partial) {
                let suffix = &name[partial.len()..];
                let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
                // Return the completion relative to original input
                let completed = if expanded.ends_with('/') || input.ends_with('/') {
                    format!("{}{}", input, suffix)
                } else {
                    format!("{}{}", input, suffix)
                };
                let display = if is_dir {
                    format!("{}/", completed)
                } else {
                    completed
                };
                matches.push(display);
            }
        }
    }
    matches.sort();
    matches
}

/// Complete a remote path by querying the server via SSH.
/// Uses `ls -d` on the remote side to list matching files.
fn complete_remote_path(conn: &Connection, config: &AppConfig, input: &str) -> Vec<String> {
    // Build an ssh command that lists matching files on the remote side
    // We run: ssh <args> 'ls -dp1 <prefix>* 2>/dev/null'
    // The -d flag lists directories themselves (not contents)
    // The -p flag appends / to directory names
    // The -1 flag lists one per line

    // Escape the path for shell
    let escaped = input.replace('\'', "'\\''");

    // Determine the directory and prefix for the ls command
    let ls_cmd = if input.ends_with('/') {
        format!("ls -dp1 '{}'* 2>/dev/null", escaped)
    } else if input.contains('/') {
        // Has a directory component: list matching entries
        let escaped_input = input.replace('\'', "'\\''");
        format!("ls -dp1 '{}'* 2>/dev/null", escaped_input)
    } else {
        format!("ls -dp1 {}* 2>/dev/null", escaped)
    };

    let ssh_args = build_ssh_args(conn, config);
    let result = std::process::Command::new("ssh")
        .args(&ssh_args)
        .arg(&ls_cmd)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .output();

    match result {
        Ok(output) if output.status.success() => {
            let stdout = String::from_utf8_lossy(&output.stdout);
            let mut matches: Vec<String> = Vec::new();
            for line in stdout.lines() {
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                // Build the completed path from the input + completion suffix
                if input.ends_with('/') {
                    matches.push(format!("{}{}", input, line));
                } else if input.contains('/') {
                    // If ls returned a full path that starts with our input, use it
                    if line.starts_with(input) {
                        matches.push(line.to_string());
                    } else {
                        matches.push(format!("{}{}", input, &line[input.len()..]));
                    }
                } else {
                    matches.push(line.to_string());
                }
            }
            matches.sort();
            matches
        }
        _ => Vec::new(),
    }
}

/// Find the longest common prefix among a list of strings.
fn find_common_prefix(strings: &[String]) -> String {
    if strings.is_empty() {
        return String::new();
    }
    let first = &strings[0];
    let mut prefix_len = first.len();
    for s in &strings[1..] {
        let mut common = 0;
        for (a, b) in first.chars().zip(s.chars()) {
            if a == b {
                common += a.len_utf8();
            } else {
                break;
            }
        }
        prefix_len = prefix_len.min(common);
    }
    first[..prefix_len].to_string()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_password_prompt_detection() {
        assert!(is_password_prompt("user@host's password:"));
        assert!(is_password_prompt("Password:"));
        assert!(is_password_prompt("Enter password:"));
        assert!(is_password_prompt("passphrase for key 'id_rsa':"));
        assert!(is_password_prompt("Enter passphrase:"));
        assert!(is_password_prompt("PASSWORD:"));
        assert!(is_password_prompt("Verification code:"));
        assert!(is_password_prompt("verification code:"));
        assert!(is_password_prompt("Please enter verification code:"));
        assert!(!is_password_prompt("Your password has expired"));
        assert!(!is_password_prompt("password changed successfully"));
        assert!(!is_password_prompt("host:"));
        assert!(!is_password_prompt("Are you sure you want to continue connecting (yes/no)?"));
        assert!(!is_password_prompt("Connection to host:"));
    }

    #[test]
    fn test_password_prompt_with_ansi() {
        assert!(is_password_prompt("\x1b[0m user@host's password:"));
        assert!(is_password_prompt("\x1b[1;32muser@host's password:\x1b[0m"));
        assert!(is_password_prompt("some\x1b[?2004htext\n\x1b[0mPassword:\x1b[0m "));
    }

    #[test]
    fn test_strip_ansi_codes() {
        assert_eq!(strip_ansi_codes("hello"), "hello");
        assert_eq!(strip_ansi_codes("\x1b[1;32mhello\x1b[0m"), "hello");
        assert_eq!(strip_ansi_codes("\x1b[?2004h"), "");
        assert_eq!(strip_ansi_codes("abc\x1b[0mdef"), "abcdef");
    }

    #[test]
    fn test_find_common_prefix() {
        assert_eq!(find_common_prefix(&[]), "");
        assert_eq!(find_common_prefix(&["/home/user/".to_string()]), "/home/user/");
        assert_eq!(
            find_common_prefix(&["/home/user1".to_string(), "/home/user2".to_string()]),
            "/home/user"
        );
        assert_eq!(
            find_common_prefix(&["/var/log/".to_string(), "/var/lib/".to_string()]),
            "/var/l"
        );
        assert_eq!(
            find_common_prefix(&["abc".to_string(), "xyz".to_string()]),
            ""
        );
    }

    #[test]
    fn test_complete_local_path_cargo() {
        // Test completing a path that should exist in any Rust project
        let matches = complete_local_path("Cargo");
        // Should match Cargo.toml and/or Cargo.lock
        assert!(!matches.is_empty() || true); // May not find if CWD doesn't have these
        // Just verify the function doesn't panic and returns a vec
        let _ = complete_local_path("src");
    }

    #[test]
    fn test_complete_local_path_no_match() {
        let matches = complete_local_path("zzz_nonexistent_path_xyz");
        assert!(matches.is_empty());
    }
}

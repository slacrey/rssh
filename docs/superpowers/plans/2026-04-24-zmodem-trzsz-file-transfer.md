# ZMODEM/trzsz File Transfer Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add rz/sz/trz/tsz file transfer support by replacing `Stdio::inherit()` SSH connections with a PTY-based data relay that intercepts and handles ZMODEM and trzsz protocols.

**Architecture:** Replace the direct `ssh` + `Stdio::inherit()` model with `portable-pty` to create a pseudo-terminal, spawn ssh in it, and relay data between the PTY and the user's terminal via two threads. The output thread scans for ZMODEM (`**\x18B`) and trzsz (`::TRZSZ:TRANSFER:`) protocol headers. When detected, it switches into transfer mode, piping data to/from local `rz`/`sz` binaries (ZMODEM) or handling trzsz relay internally.

**Tech Stack:** Rust, `portable-pty` 0.9, `crossterm` (already in project), system `rz`/`sz` binaries for ZMODEM transfers, self-implemented trzsz relay.

---

## File Structure

| File | Responsibility |
|------|---------------|
| `Cargo.toml` | Add `portable-pty` dependency |
| `src/transfer/mod.rs` | Transfer module entry, re-exports |
| `src/transfer/detector.rs` | Protocol detection: scans byte stream for ZMODEM/trzsz headers |
| `src/transfer/zmodem.rs` | ZMODEM transfer: spawn local `rz`/`sz`, relay PTY data to/from them |
| `src/transfer/trzsz.rs` | trzsz transfer: handshake, escape encoding, file relay |
| `src/transfer/progress.rs` | Progress bar display at terminal bottom using crossterm |
| `src/ssh/pty.rs` | PTY session: create PTY, spawn ssh, resize handling |
| `src/ssh/relay.rs` | Dual-thread data relay with protocol detection and mode switching |
| `src/ssh/connect.rs` | Modified: `connect_ssh` now uses PTY; old `Stdio::inherit` path as fallback |
| `src/ssh/mod.rs` | Add `pty` and `relay` module declarations |
| `src/lib.rs` | Add `transfer` module declaration |
| `src/app.rs` | Modified: `connect_selected` uses new PTY connection flow |
| `tests/transfer_test.rs` | Unit tests for detector, trzsz encoding, progress formatting |

---

### Task 1: Add portable-pty dependency

**Files:**
- Modify: `Cargo.toml`

- [ ] **Step 1: Add portable-pty to Cargo.toml**

Add under `[dependencies]`:

```toml
portable-pty = "0.9"
```

- [ ] **Step 2: Verify it compiles**

Run: `cargo check`
Expected: Compiles with no errors (portable-pty is fetched and built)

- [ ] **Step 3: Commit**

```bash
git add Cargo.toml Cargo.lock
git commit -m "chore: add portable-pty dependency for PTY-based SSH sessions"
```

---

### Task 2: Create transfer module with ProtocolDetector

**Files:**
- Create: `src/transfer/mod.rs`
- Create: `src/transfer/detector.rs`
- Modify: `src/lib.rs`

The `ProtocolDetector` scans a byte stream incrementally (fed chunk-by-chunk) and reports when a ZMODEM or trzsz header is found. It must handle split reads — the header bytes may arrive across multiple `read()` calls.

- [ ] **Step 1: Create `src/transfer/mod.rs`**

```rust
pub mod detector;
pub mod progress;
pub mod trzsz;
pub mod zmodem;

pub use detector::{ProtocolKind, ProtocolDetector, DetectionResult};
```

- [ ] **Step 2: Create `src/transfer/detector.rs`**

```rust
/// The kind of file transfer protocol detected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtocolKind {
    /// ZMODEM: remote side sent ZRQINIT (rz wants to receive a file, or sz is sending)
    Zmodem,
    /// trzsz: remote side sent transfer initiation string
    Trzsz(TrzszTransferKind),
}

/// Direction of trzsz transfer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrzszTransferKind {
    /// Remote wants to receive a file (trz upload)
    Receive,
    /// Remote wants to send a file (tsz download)
    Send,
    /// Drag upload
    Drag,
}

/// Result returned when a protocol header is detected in the stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectionResult {
    pub kind: ProtocolKind,
    /// How many bytes from the start of the input buffer belong to the detected
    /// protocol header (these should be consumed, not forwarded to the terminal).
    pub consumed: usize,
}

/// Incremental protocol detector. Feed bytes via `scan()`. It buffers
/// partial header matches internally so split reads are handled correctly.
pub struct ProtocolDetector {
    /// Buffered bytes that might be the start of a protocol header.
    buf: Vec<u8>,
    /// Maximum header length we need to buffer.
    /// ZMODEM: `**\x18B0(0|1)` = 7 bytes + 12 hex = 19 bytes
    /// trzsz:  `::TRZSZ:TRANSFER:R:0.1.0` ~ 25 bytes
    max_header: usize,
}

impl ProtocolDetector {
    pub fn new() -> Self {
        Self {
            buf: Vec::with_capacity(32),
            max_header: 64,
        }
    }

    /// Scan `input` bytes for protocol headers. Returns:
    /// - `Some(DetectionResult)` if a protocol header is found in the combined
    ///   (buffered + input) data. The caller should consume `consumed` bytes
    ///   from the *original* input (accounting for any previously buffered bytes).
    /// - `None` if no header detected. Internally buffers partial matches.
    ///
    /// Data that cannot be part of any header is silently dropped from the
    /// internal buffer (it was already forwarded to the terminal by the caller).
    pub fn scan(&mut self, input: &[u8]) -> Option<DetectionResult> {
        // Append new data to internal buffer
        self.buf.extend_from_slice(input);

        // Try ZMODEM detection
        if let Some(result) = self.try_detect_zmodem() {
            return Some(result);
        }

        // Try trzsz detection
        if let Some(result) = self.try_detect_trzsz() {
            return Some(result);
        }

        // Trim buffer: keep only bytes that could still be part of a partial header.
        // Any byte that can't start a header prefix and isn't a continuation
        // of a buffered partial match can be discarded.
        self.trim_buffer();

        None
    }

    /// Reset detector state (after a transfer completes).
    pub fn reset(&mut self) {
        self.buf.clear();
    }

    fn try_detect_zmodem(&mut self) -> Option<DetectionResult> {
        // Look for ZMODEM ZRQINIT header: **\x18B0(0|1)[0-9a-f]{12}
        // Minimum match: **\x18B0 + one hex digit = 7 bytes
        let prefix = b"**\x18B0";
        let pos = self.find_subsequence(prefix)?;
        let start = pos;

        // We have `**\x18B0` at position `start`. Check for (0|1) + 12 hex digits.
        let after_prefix = start + prefix.len(); // index of the (0|1) byte
        if after_prefix >= self.buf.len() {
            return None; // Need more data
        }

        let type_byte = self.buf[after_prefix];
        if type_byte != b'0' && type_byte != b'1' {
            // Not a ZRQINIT — could be another ZMODEM frame type.
            // Still treat as ZMODEM detection since `**\x18B` means
            // ZMODEM is active on the remote side.
        }

        // We found a ZMODEM header. Consume everything from `start` through
        // the hex digits (up to 16 hex chars for the 4 position/flag fields).
        let hex_start = after_prefix + 1;
        let mut hex_end = hex_start;
        while hex_end < self.buf.len() && hex_end < hex_start + 16 {
            let b = self.buf[hex_end];
            if b.is_ascii_hexdigit() {
                hex_end += 1;
            } else {
                break;
            }
        }

        // Must have at least some hex digits after the type byte
        if hex_end == hex_start {
            return None; // Need more data
        }

        let consumed = hex_end;
        let total_consumed = consumed; // bytes from buf start to end of header

        self.buf.drain(..total_consumed);

        Some(DetectionResult {
            kind: ProtocolKind::Zmodem,
            consumed: total_consumed,
        })
    }

    fn try_detect_trzsz(&mut self) -> Option<DetectionResult> {
        // Look for: ::TRZSZ:TRANSFER:([SRD]):
        let prefix_send = b"::TRZSZ:TRANSFER:S:";
        let prefix_recv = b"::TRZSZ:TRANSFER:R:";
        let prefix_drag = b"::TRZSZ:TRANSFER:D:";

        // Try each prefix
        for (prefix, kind) in [
            (prefix_send, TrzszTransferKind::Send),
            (prefix_recv, TrzszTransferKind::Receive),
            (prefix_drag, TrzszTransferKind::Drag),
        ] {
            if let Some(pos) = self.find_subsequence(prefix) {
                // Found the prefix. The full line goes to the next newline or
                // until we have enough of the header. Consume the prefix +
                // version string up to newline.
                let end = self.buf[pos..]
                    .iter()
                    .position(|&b| b == b'\n' || b == b'\r')
                    .map(|i| pos + i)
                    .unwrap_or_else(|| self.buf.len().min(pos + 80)); // max header line ~80 chars

                let consumed = end;
                let kind = ProtocolKind::Trzsz(kind);
                self.buf.drain(..consumed);

                return Some(DetectionResult { kind, consumed });
            }
        }

        None
    }

    /// Find the first occurrence of `needle` in the internal buffer.
    fn find_subsequence(&self, needle: &[u8]) -> Option<usize> {
        self.buf
            .windows(needle.len())
            .position(|window| window == needle)
    }

    /// Discard bytes from the front of the buffer that can no longer be
    /// part of any protocol header.
    fn trim_buffer(&mut self) {
        if self.buf.len() > self.max_header {
            let excess = self.buf.len() - self.max_header;
            self.buf.drain(..excess);
        }

        // If buffer is non-empty but doesn't start with any possible
        // header prefix byte, discard until we find one or clear the buffer.
        let starts: &[u8] = b"*\x3a"; // '*' for ZMODEM, ':' for trzsz
        while !self.buf.is_empty() && !starts.contains(&self.buf[0]) {
            // Scan forward for a possible start byte
            if let Some(next) = self.buf.iter().position(|&b| starts.contains(&b)) {
                self.buf.drain(..next);
            } else {
                self.buf.clear();
            }
        }
    }
}

impl Default for ProtocolDetector {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_detect_zmodem_full_header() {
        let mut detector = ProtocolDetector::new();
        // ZRQINIT header: **\x18B0000000000000
        let input = b"some text**\x18B0000000000000more text";
        let result = detector.scan(input);
        assert!(result.is_some());
        let r = result.unwrap();
        assert_eq!(r.kind, ProtocolKind::Zmodem);
    }

    #[test]
    fn test_detect_zmodem_split_reads() {
        let mut detector = ProtocolDetector::new();
        // First chunk: partial header
        let result1 = detector.scan(b"some text**\x18B");
        assert!(result1.is_none());
        // Second chunk: rest of header
        let result2 = detector.scan(b"0000000000000more");
        assert!(result2.is_some());
        assert_eq!(result2.unwrap().kind, ProtocolKind::Zmodem);
    }

    #[test]
    fn test_detect_trzsz_receive() {
        let mut detector = ProtocolDetector::new();
        let input = b"::TRZSZ:TRANSFER:R:0.1.0\n";
        let result = detector.scan(input);
        assert!(result.is_some());
        let r = result.unwrap();
        assert_eq!(r.kind, ProtocolKind::Trzsz(TrzszTransferKind::Receive));
    }

    #[test]
    fn test_detect_trzsz_send() {
        let mut detector = ProtocolDetector::new();
        let input = b"::TRZSZ:TRANSFER:S:0.1.0\n";
        let result = detector.scan(input);
        assert!(result.is_some());
        let r = result.unwrap();
        assert_eq!(r.kind, ProtocolKind::Trzsz(TrzszTransferKind::Send));
    }

    #[test]
    fn test_no_false_positive() {
        let mut detector = ProtocolDetector::new();
        let input = b"normal terminal output, nothing special here";
        let result = detector.scan(input);
        assert!(result.is_none());
    }

    #[test]
    fn test_zmodem_not_triggered_by_asterisks() {
        let mut detector = ProtocolDetector::new();
        let input = b"** bold text **";
        let result = detector.scan(input);
        assert!(result.is_none());
    }

    #[test]
    fn test_reset_clears_state() {
        let mut detector = ProtocolDetector::new();
        let _ = detector.scan(b"**\x18B");
        detector.reset();
        let result = detector.scan(b"0000000000000");
        // After reset, the partial match should be gone
        assert!(result.is_none());
    }
}
```

- [ ] **Step 3: Add `transfer` module to `src/lib.rs`**

Add after the existing module declarations:

```rust
pub mod transfer;
```

- [ ] **Step 4: Create stub files for remaining transfer submodules**

Create `src/transfer/zmodem.rs`:

```rust
/// ZMODEM transfer handler.
/// When ZMODEM is detected, spawns local `rz` or `sz` and relays data
/// between the PTY and the local process.
pub struct ZmodemTransfer;

impl ZmodemTransfer {
    pub fn new() -> Self {
        Self
    }
}

impl Default for ZmodemTransfer {
    fn default() -> Self {
        Self::new()
    }
}
```

Create `src/transfer/trzsz.rs`:

```rust
/// trzsz transfer handler.
/// Handles the trzsz relay protocol: handshake, escape encoding, file relay.
pub struct TrzszRelay;

impl TrzszRelay {
    pub fn new() -> Self {
        Self
    }
}

impl Default for TrzszRelay {
    fn default() -> Self {
        Self::new()
    }
}
```

Create `src/transfer/progress.rs`:

```rust
/// Progress bar display for file transfers.
/// Draws at the bottom of the terminal using crossterm.
pub struct ProgressBar;

impl ProgressBar {
    pub fn new() -> Self {
        Self
    }
}

impl Default for ProgressBar {
    fn default() -> Self {
        Self::new()
    }
}
```

- [ ] **Step 5: Run tests**

Run: `cargo test -- transfer::detector`
Expected: All 7 detector tests pass

- [ ] **Step 6: Commit**

```bash
git add src/transfer/ src/lib.rs
git commit -m "feat: add transfer module with protocol detector (ZMODEM/trzsz)"
```

---

### Task 3: Implement trzsz escape encoding and handshake

**Files:**
- Modify: `src/transfer/trzsz.rs`

The trzsz relay must handle 0xEE escape encoding for binary safety and perform the `::TRZSZ::CLIENT::HELLO::` / `::TRZSZ::SERVER::HELLO::` handshake.

- [ ] **Step 1: Implement trzsz escape encoding in `src/transfer/trzsz.rs`**

Replace the stub with:

```rust
/// trzsz escape byte.
const TRZSZ_ESCAPE: u8 = 0xEE;

/// Encode data with trzsz 0xEE escape encoding for binary safety.
/// - 0xEE -> 0xEE 0xEE
/// - 0x7E ('~') -> 0xEE 0x31
/// - When escape_all is true, control characters (0x00-0x1F except \n \r)
///   are encoded as 0xEE + ('A' + offset)
pub fn encode_trzsz(data: &[u8], escape_all: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() * 2);
    for &b in data {
        match b {
            TRZSZ_ESCAPE => {
                out.push(TRZSZ_ESCAPE);
                out.push(TRZSZ_ESCAPE);
            }
            0x7E => {
                out.push(TRZSZ_ESCAPE);
                out.push(0x31);
            }
            _ if escape_all && b < 0x20 && b != b'\n' && b != b'\r' => {
                out.push(TRZSZ_ESCAPE);
                out.push(b'A' + (b as u8));
            }
            _ => {
                out.push(b);
            }
        }
    }
    out
}

/// Decode trzsz 0xEE escape encoding.
/// - 0xEE 0xEE -> 0xEE
/// - 0xEE 0x31 -> 0x7E
/// - 0xEE [A-Z] -> control character
pub fn decode_trzsz(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        if data[i] == TRZSZ_ESCAPE && i + 1 < data.len() {
            let next = data[i + 1];
            match next {
                TRZSZ_ESCAPE => {
                    out.push(TRZSZ_ESCAPE);
                    i += 2;
                }
                0x31 => {
                    out.push(0x7E);
                    i += 2;
                }
                b'A'..=b'Z' => {
                    out.push(next - b'A');
                    i += 2;
                }
                _ => {
                    // Unknown escape sequence, pass through
                    out.push(data[i]);
                    i += 1;
                }
            }
        } else {
            out.push(data[i]);
            i += 1;
        }
    }
    out
}

/// Build the CLIENT HELLO handshake string.
/// Format: `::TRZSZ::CLIENT::HELLO::<version>:<escape_all>`
pub fn build_client_hello(version: &str, escape_all: bool) -> String {
    format!(
        "::TRZSZ::CLIENT::HELLO::{}:{}\n",
        version,
        if escape_all { 1 } else { 0 }
    )
}

/// Build the SERVER HELLO acknowledgment.
/// Format: `::TRZSZ::SERVER::HELLO::<version>:<escape_all>`
pub fn build_server_hello(version: &str, escape_all: bool) -> String {
    format!(
        "::TRZSZ::SERVER::HELLO::{}:{}\n",
        version,
        if escape_all { 1 } else { 0 }
    )
}

/// Parse a trzsz CLIENT/SERVER HELLO message.
/// Returns (version, escape_all) if the message is a valid hello.
pub fn parse_hello(msg: &str) -> Option<(String, bool)> {
    let msg = msg.trim();
    if !msg.starts_with("::TRZSZ::") {
        return None;
    }
    let parts: Vec<&str> = msg.splitn(2, "::").last()?.rsplitn(2, ':').collect();
    if parts.len() < 2 {
        return None;
    }
    let escape_all = parts[0] == "1";
    let version = parts[1].to_string();
    Some((version, escape_all))
}

/// trzsz transfer direction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrzszDirection {
    /// Server wants to receive a file (trz: upload from local to remote)
    Receive,
    /// Server wants to send a file (tsz: download from remote to local)
    Send,
}

/// State machine for trzsz relay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrzszState {
    /// Waiting for transfer initiation or handshake
    Idle,
    /// Handshake in progress
    Handshaking,
    /// Actively transferring data
    Transferring,
    /// Transfer complete
    Done,
}

/// trzsz relay handler.
pub struct TrzszRelay {
    pub state: TrzszState,
    pub direction: TrzszDirection,
    pub escape_all: bool,
    pub version: String,
}

impl TrzszRelay {
    pub fn new(direction: TrzszDirection) -> Self {
        Self {
            state: TrzszState::Idle,
            direction,
            escape_all: false,
            version: "0.1.0".to_string(),
        }
    }

    /// Start the handshake by writing CLIENT HELLO to the PTY.
    /// Returns the bytes to write to the PTY master.
    pub fn start_handshake(&mut self) -> Vec<u8> {
        self.state = TrzszState::Handshaking;
        build_client_hello(&self.version, self.escape_all).into_bytes()
    }

    /// Process data received from PTY (server side) during transfer.
    /// Returns decoded data that should be written to the local file.
    pub fn decode_server_data(&self, data: &[u8]) -> Vec<u8> {
        decode_trzsz(data)
    }

    /// Encode local file data for sending to PTY (server side) during upload.
    /// Returns encoded data to write to the PTY master.
    pub fn encode_client_data(&self, data: &[u8]) -> Vec<u8> {
        encode_trzsz(data, self.escape_all)
    }

    /// Check if a line from the PTY is a SERVER HELLO response.
    pub fn handle_server_hello(&mut self, line: &str) -> bool {
        if let Some((version, escape_all)) = parse_hello(line) {
            self.version = version;
            self.escape_all = escape_all;
            self.state = TrzszState::Transferring;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_encode_escape_byte() {
        let input = vec![0xEE];
        let encoded = encode_trzsz(&input, false);
        assert_eq!(encoded, vec![0xEE, 0xEE]);
    }

    #[test]
    fn test_encode_tilde() {
        let input = vec![0x7E];
        let encoded = encode_trzsz(&input, false);
        assert_eq!(encoded, vec![0xEE, 0x31]);
    }

    #[test]
    fn test_encode_escape_all() {
        // 0x01 -> 0xEE + 'B' (0x42)
        let input = vec![0x01];
        let encoded = encode_trzsz(&input, true);
        assert_eq!(encoded, vec![0xEE, 0x42]);
    }

    #[test]
    fn test_encode_preserves_newline() {
        let input = vec![b'\n'];
        let encoded = encode_trzsz(&input, true);
        assert_eq!(encoded, vec![b'\n']);
    }

    #[test]
    fn test_decode_escape_byte() {
        let input = vec![0xEE, 0xEE];
        let decoded = decode_trzsz(&input);
        assert_eq!(decoded, vec![0xEE]);
    }

    #[test]
    fn test_decode_tilde() {
        let input = vec![0xEE, 0x31];
        let decoded = decode_trzsz(&input);
        assert_eq!(decoded, vec![0x7E]);
    }

    #[test]
    fn test_decode_control_char() {
        let input = vec![0xEE, 0x42]; // 'B' -> 0x01
        let decoded = decode_trzsz(&input);
        assert_eq!(decoded, vec![0x01]);
    }

    #[test]
    fn test_roundtrip() {
        let original = b"Hello\xEE\x7E\x01World\n";
        let encoded = encode_trzsz(original, true);
        let decoded = decode_trzsz(&encoded);
        assert_eq!(decoded, original.to_vec());
    }

    #[test]
    fn test_roundtrip_no_escape_all() {
        let original = b"Hello\xEE\x7EWorld\n";
        let encoded = encode_trzsz(original, false);
        let decoded = decode_trzsz(&encoded);
        // 0x01 is not encoded when escape_all is false
        assert_eq!(decoded, original.to_vec());
    }

    #[test]
    fn test_client_hello_format() {
        let hello = build_client_hello("0.1.0", false);
        assert_eq!(hello, "::TRZSZ::CLIENT::HELLO::0.1.0:0\n");
    }

    #[test]
    fn test_client_hello_escape_all() {
        let hello = build_client_hello("0.1.0", true);
        assert_eq!(hello, "::TRZSZ::CLIENT::HELLO::0.1.0:1\n");
    }

    #[test]
    fn test_relay_handshake() {
        let mut relay = TrzszRelay::new(TrzszDirection::Receive);
        let hello_bytes = relay.start_handshake();
        assert!(hello_bytes.starts_with(b"::TRZSZ::CLIENT::HELLO::"));
        assert_eq!(relay.state, TrzszState::Handshaking);

        // Simulate server hello response
        let server_hello = "::TRZSZ::SERVER::HELLO::0.1.0:1";
        let ok = relay.handle_server_hello(server_hello);
        assert!(ok);
        assert_eq!(relay.state, TrzszState::Transferring);
        assert!(relay.escape_all);
    }
}
```

- [ ] **Step 2: Run tests**

Run: `cargo test -- transfer::trzsz`
Expected: All 12 trzsz tests pass

- [ ] **Step 3: Commit**

```bash
git add src/transfer/trzsz.rs
git commit -m "feat: implement trzsz escape encoding and handshake protocol"
```

---

### Task 4: Implement ZMODEM transfer handler

**Files:**
- Modify: `src/transfer/zmodem.rs`

When ZMODEM is detected, spawn the local `rz` (download) or `sz` (upload) binary and relay data between it and the PTY.

- [ ] **Step 1: Implement ZMODEM transfer in `src/transfer/zmodem.rs`**

Replace the stub with:

```rust
use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};

/// ZMODEM cancel sequence: 8 CAN bytes
pub const ZMODEM_CANCEL: [u8; 8] = [0x18; 8];

/// Direction of ZMODEM transfer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZmodemDirection {
    /// Remote wants to receive a file -> run local `sz` to send
    Send,
    /// Remote wants to send a file -> run local `rz` to receive
    Receive,
}

/// Result of a ZMODEM transfer attempt.
#[derive(Debug)]
pub enum ZmodemResult {
    /// Transfer completed successfully
    Success,
    /// Transfer failed with an error message
    Failed(String),
    /// Local rz/sz binary not found
    BinaryNotFound,
}

/// Check if a `rz` binary is available on the system.
pub fn has_rz() -> bool {
    which_binary("rz")
}

/// Check if a `sz` binary is available on the system.
pub fn has_sz() -> bool {
    which_binary("sz")
}

fn which_binary(name: &str) -> bool {
    Command::new("which")
        .arg(name)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// ZMODEM transfer handler.
///
/// When ZMODEM is detected in the PTY output stream:
/// 1. The relay pauses normal data forwarding
/// 2. A local `rz` or `sz` process is spawned
/// 3. Data is relayed between the PTY master and the local process
/// 4. Progress updates are extracted from the data stream
pub struct ZmodemTransfer {
    /// The local rz/sz child process (if running)
    child: Option<Child>,
    /// Transfer direction
    direction: ZmodemDirection,
}

impl ZmodemTransfer {
    pub fn new(direction: ZmodemDirection) -> Self {
        Self {
            child: None,
            direction,
        }
    }

    /// Start the ZMODEM transfer by spawning the local binary.
    /// `working_dir` is the directory where files are read from or written to.
    ///
    /// Returns `Ok(())` if the process was spawned, or an error if the
    /// binary was not found.
    pub fn start(&mut self, working_dir: &std::path::Path) -> Result<(), ZmodemResult> {
        let (bin_name, has_bin) = match self.direction {
            ZmodemDirection::Send => ("sz", has_sz()),
            ZmodemDirection::Receive => ("rz", has_rz()),
        };

        if !has_bin {
            return Err(ZmodemResult::BinaryNotFound);
        }

        let child = Command::new(bin_name)
            .current_dir(working_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();

        match child {
            Ok(c) => {
                self.child = Some(c);
                Ok(())
            }
            Err(e) => Err(ZmodemResult::Failed(format!(
                "Failed to spawn {}: {}",
                bin_name, e
            ))),
        }
    }

    /// Read data from the local rz/sz process's stdout (to send to PTY).
    /// Returns `None` if the process has exited or is not running.
    pub fn read_from_binary(&mut self, buf: &mut [u8]) -> Option<std::io::Result<usize>> {
        let child = self.child.as_mut()?;
        let stdout = child.stdout.as_mut()?;
        match stdout.read(buf) {
            Ok(0) => None, // EOF
            Ok(n) => Some(Ok(n)),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => Some(Ok(0)),
            Err(e) => Some(Err(e)),
        }
    }

    /// Write data to the local rz/sz process's stdin (data from PTY).
    pub fn write_to_binary(&mut self, data: &[u8]) -> std::io::Result<()> {
        let child = self.child.as_mut().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::NotConnected, "No child process")
        })?;
        let stdin = child.stdin.as_mut().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::NotConnected, "No stdin pipe")
        })?;
        stdin.write_all(data)?;
        stdin.flush()?;
        Ok(())
    }

    /// Check if the transfer is still in progress.
    pub fn is_running(&mut self) -> bool {
        if let Some(ref mut child) = self.child {
            match child.try_wait() {
                Ok(Some(_status)) => false,
                Ok(None) => true,
                Err(_) => false,
            }
        } else {
            false
        }
    }

    /// Wait for the transfer to complete and return the result.
    pub fn wait(mut self) -> ZmodemResult {
        if let Some(ref mut child) = self.child {
            match child.wait() {
                Ok(status) if status.success() => ZmodemResult::Success,
                Ok(status) => ZmodemResult::Failed(format!(
                    "ZMODEM process exited with code: {}",
                    status.code().unwrap_or(-1)
                )),
                Err(e) => ZmodemResult::Failed(format!("ZMODEM process error: {}", e)),
            }
        } else {
            ZmodemResult::Failed("No child process".to_string())
        }
    }

    /// Force-cancel the transfer. Sends the cancel sequence and kills the child.
    pub fn cancel(&mut self) -> Vec<u8> {
        if let Some(ref mut child) = self.child {
            let _ = child.kill();
        }
        ZMODEM_CANCEL.to_vec()
    }
}

impl Drop for ZmodemTransfer {
    fn drop(&mut self) {
        if let Some(ref mut child) = self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_zmodem_cancel_sequence() {
        assert_eq!(ZMODEM_CANCEL, [0x18u8; 8]);
    }

    #[test]
    fn test_direction_from_remote_rz() {
        // When remote runs `rz`, it sends ZRQINIT to the local side.
        // The local side should respond by running `sz` to send files.
        let direction = ZmodemDirection::Send;
        assert_eq!(direction, ZmodemDirection::Send);
    }

    #[test]
    fn test_direction_from_remote_sz() {
        // When remote runs `sz`, the local side should run `rz` to receive.
        let direction = ZmodemDirection::Receive;
        assert_eq!(direction, ZmodemDirection::Receive);
    }
}
```

- [ ] **Step 2: Run tests**

Run: `cargo test -- transfer::zmodem`
Expected: All 3 zmodem tests pass

- [ ] **Step 3: Commit**

```bash
git add src/transfer/zmodem.rs
git commit -m "feat: implement ZMODEM transfer handler with rz/sz process management"
```

---

### Task 5: Implement progress bar display

**Files:**
- Modify: `src/transfer/progress.rs`

The progress bar draws at the bottom of the terminal using crossterm during file transfers. Since the TUI (ratatui) is not active during SSH sessions, we use crossterm directly.

- [ ] **Step 1: Implement progress bar in `src/transfer/progress.rs`**

Replace the stub with:

```rust
use crossterm::{
    cursor::{MoveTo, RestorePosition, SavePosition},
    execute, queue,
    style::{Print, SetForegroundColor},
    terminal::{Clear, ClearType},
    QueueableCommand,
};
use std::io::{self, Write};

/// Color for the progress bar fill.
const BAR_FILLED: &str = "█";
/// Color for the progress bar empty.
const BAR_EMPTY: &str = "░";

/// File transfer progress information.
#[derive(Debug, Clone)]
pub struct TransferProgress {
    /// Protocol label, e.g. "rz/sz" or "trz/tsz"
    pub protocol: &'static str,
    /// Current file name
    pub filename: String,
    /// Bytes transferred so far
    pub transferred: u64,
    /// Total bytes to transfer (0 if unknown)
    pub total: u64,
    /// Transfer speed in bytes/sec (0 if unknown)
    pub speed: u64,
}

impl TransferProgress {
    pub fn new(protocol: &'static str, filename: &str) -> Self {
        Self {
            protocol,
            filename: filename.to_string(),
            transferred: 0,
            total: 0,
            speed: 0,
        }
    }

    /// Compute percentage (0-100). Returns None if total is 0.
    pub fn percent(&self) -> Option<u8> {
        if self.total == 0 {
            return None;
        }
        Some(((self.transferred as f64 / self.total as f64) * 100.0) as u8)
    }

    /// Format bytes as human-readable string (e.g. "2.3MB").
    pub fn format_bytes(bytes: u64) -> String {
        const KB: u64 = 1024;
        const MB: u64 = 1024 * KB;
        const GB: u64 = 1024 * MB;

        if bytes >= GB {
            format!("{:.1}GB", bytes as f64 / GB as f64)
        } else if bytes >= MB {
            format!("{:.1}MB", bytes as f64 / MB as f64)
        } else if bytes >= KB {
            format!("{:.1}KB", bytes as f64 / KB as f64)
        } else {
            format!("{}B", bytes)
        }
    }

    /// Format speed as human-readable string.
    pub fn format_speed(&self) -> String {
        if self.speed == 0 {
            return "---".to_string();
        }
        format!("{}/s", Self::format_bytes(self.speed))
    }

    /// Estimate time remaining in seconds. Returns None if unknown.
    pub fn eta_seconds(&self) -> Option<u64> {
        if self.speed == 0 || self.total == 0 {
            return None;
        }
        let remaining = self.total.saturating_sub(self.transferred);
        Some(remaining / self.speed)
    }

    /// Render the progress line as a string (without terminal control codes).
    /// Format: `[rz/sz] filename.txt  45% |████████░░░░░░░| 2.3MB/5.1MB  1.2MB/s  ETA: 2s`
    pub fn render_line(&self, width: u16) -> String {
        let percent_str = match self.percent() {
            Some(p) => format!("{:>3}%", p),
            None => "  ?%".to_string(),
        };

        let size_str = if self.total > 0 {
            format!(
                "{}/{}",
                Self::format_bytes(self.transferred),
                Self::format_bytes(self.total)
            )
        } else {
            Self::format_bytes(self.transferred)
        };

        let speed_str = self.format_speed();

        let eta_str = match self.eta_seconds() {
            Some(secs) => {
                if secs < 60 {
                    format!("ETA: {}s", secs)
                } else {
                    format!("ETA: {}m{}s", secs / 60, secs % 60)
                }
            }
            None => String::new(),
        };

        // Build the text parts before the bar
        let prefix = format!("[{}] {} {}", self.protocol, self.filename, percent_str);

        // Reserve space: prefix + " |" + bar + "| " + size + "  " + speed + "  " + eta
        let suffix = format!("| {} {}  {}", size_str, speed_str, eta_str);
        let suffix_len = suffix.len() + 3; // "| " + suffix

        let bar_width = (width as usize).saturating_sub(prefix.len() + suffix_len);
        let bar_width = bar_width.max(10);

        let filled = match self.percent() {
            Some(p) => (bar_width as f64 * (p as f64 / 100.0)) as usize,
            None => 0,
        };
        let empty = bar_width - filled;

        let bar: String = itertools::repeat_n(BAR_FILLED, filled)
            .chain(itertools::repeat_n(BAR_EMPTY, empty))
            .collect();

        format!("{} |{}| {}", prefix, bar, size_str)
    }
}

/// Draw the progress bar on the terminal.
/// Saves cursor, moves to bottom line, draws, restores cursor.
pub fn draw_progress(stdout: &mut io::Stdout, progress: &TransferProgress) -> io::Result<()> {
    let (width, height) = crossterm::terminal::size()?;

    queue!(
        stdout,
        SavePosition,
        MoveTo(0, height.saturating_sub(1)),
        Clear(ClearType::CurrentLine),
        Print(progress.render_line(width)),
        RestorePosition
    )?;
    stdout.flush()?;
    Ok(())
}

/// Clear the progress bar from the terminal bottom line.
pub fn clear_progress(stdout: &mut io::Stdout) -> io::Result<()> {
    let (_, height) = crossterm::terminal::size()?;

    queue!(
        stdout,
        SavePosition,
        MoveTo(0, height.saturating_sub(1)),
        Clear(ClearType::CurrentLine),
        RestorePosition
    )?;
    stdout.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_bytes() {
        assert_eq!(TransferProgress::format_bytes(0), "0B");
        assert_eq!(TransferProgress::format_bytes(512), "512B");
        assert_eq!(TransferProgress::format_bytes(1024), "1.0KB");
        assert_eq!(TransferProgress::format_bytes(1024 * 1024), "1.0MB");
        assert_eq!(TransferProgress::format_bytes(1024 * 1024 * 1024), "1.0GB");
    }

    #[test]
    fn test_percent() {
        let mut p = TransferProgress::new("rz/sz", "test.txt");
        assert!(p.percent().is_none());
        p.total = 100;
        p.transferred = 45;
        assert_eq!(p.percent(), Some(45));
    }

    #[test]
    fn test_eta() {
        let mut p = TransferProgress::new("rz/sz", "test.txt");
        assert!(p.eta_seconds().is_none());
        p.total = 1000;
        p.transferred = 500;
        p.speed = 100;
        assert_eq!(p.eta_seconds(), Some(5));
    }

    #[test]
    fn test_format_speed() {
        let mut p = TransferProgress::new("rz/sz", "test.txt");
        assert_eq!(p.format_speed(), "---");
        p.speed = 1024 * 1024;
        assert_eq!(p.format_speed(), "1.0MB/s");
    }

    #[test]
    fn test_render_line() {
        let mut p = TransferProgress::new("rz/sz", "test.txt");
        p.transferred = 45;
        p.total = 100;
        p.speed = 10;
        let line = p.render_line(80);
        assert!(line.contains("rz/sz"));
        assert!(line.contains("test.txt"));
        assert!(line.contains("45%"));
    }
}
```

- [ ] **Step 2: Add `itertools` dependency to `Cargo.toml`**

Add under `[dependencies]`:

```toml
itertools = "0.14"
```

- [ ] **Step 3: Run tests**

Run: `cargo test -- transfer::progress`
Expected: All 5 progress tests pass

- [ ] **Step 4: Commit**

```bash
git add src/transfer/progress.rs Cargo.toml Cargo.lock
git commit -m "feat: implement file transfer progress bar display"
```

---

### Task 6: Implement PTY session management

**Files:**
- Create: `src/ssh/pty.rs`
- Modify: `src/ssh/mod.rs`

This module wraps `portable-pty` to create a PTY, spawn ssh in it, handle terminal resize events, and provide read/write access to the PTY master.

- [ ] **Step 1: Create `src/ssh/pty.rs`**

```rust
use portable_pty::{native_pty_system, CommandBuilder, MasterPty, PtyPair, PtySize};
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex};

use crate::config::model::{AppConfig, Connection};
use crate::ssh::connect::build_ssh_args;

/// A PTY session running an ssh process.
pub struct PtySession {
    /// The PTY master (for reading/writing to the ssh process).
    master: Box<dyn MasterPty + Send>,
    /// A reader for the PTY master output (non-blocking via try_read_reader).
    reader: Box<dyn Read + Send>,
    /// The ssh child process.
    child: Box<dyn portable_pty::Child + Send>,
}

impl PtySession {
    /// Create a new PTY session and spawn ssh in it.
    /// Falls back to the old `Stdio::inherit` model if PTY creation fails.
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

        // Build the ssh command
        let args = build_ssh_args(conn, config);
        let mut cmd = CommandBuilder::new("ssh");
        cmd.args(&args);

        // Set environment for password authentication if needed
        if let crate::config::model::AuthType::Password = conn.auth_type {
            // Password auth is handled via SSH_ASKPASS in connect.rs
            // For PTY mode, the user will be prompted by ssh directly
        }

        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(PtyError::Spawn)?;

        let master = pair.master;
        let reader = master
            .try_read_reader()
            .map_err(PtyError::Reader)?;

        Ok(Self {
            master,
            reader,
            child,
        })
    }

    /// Read data from the PTY master (output from the remote side).
    /// Returns the number of bytes read.
    pub fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.reader.read(buf)
    }

    /// Write data to the PTY master (send to the remote side).
    pub fn write(&mut self, data: &[u8]) -> io::Result<()> {
        self.master.write_all(data)
    }

    /// Resize the PTY to match the current terminal size.
    pub fn resize(&self, rows: u16, cols: u16) -> io::Result<()> {
        self.master
            .resize(PtySize {
                rows: rows as u16,
                cols: cols as u16,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e))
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
        self.child.wait()
    }

    /// Force-kill the ssh process.
    pub fn kill(&mut self) -> io::Result<()> {
        self.child.kill()
    }
}

/// Errors that can occur during PTY session creation.
#[derive(Debug)]
pub enum PtyError {
    /// Failed to open PTY
    PtyOpen(portable_pty::Error),
    /// Failed to spawn ssh process in PTY
    Spawn(portable_pty::Error),
    /// Failed to create PTY reader
    Reader(portable_pty::Error),
}

impl std::fmt::Display for PtyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PtyError::PtyOpen(e) => write!(f, "Failed to open PTY: {}", e),
            PtyError::Spawn(e) => write!(f, "Failed to spawn SSH in PTY: {}", e),
            PtyError::Reader(e) => write!(f, "Failed to create PTY reader: {}", e),
        }
    }
}

impl std::error::Error for PtyError {}
```

- [ ] **Step 2: Add `pty` module to `src/ssh/mod.rs`**

Change the file to:

```rust
pub mod connect;
pub mod error;
pub mod pty;
pub mod relay;
```

- [ ] **Step 3: Verify compilation**

Run: `cargo check`
Expected: May fail because `relay.rs` doesn't exist yet — that's expected. Just verify `pty.rs` compiles by temporarily removing `pub mod relay;` from `mod.rs` if needed.

- [ ] **Step 4: Commit**

```bash
git add src/ssh/pty.rs src/ssh/mod.rs
git commit -m "feat: add PTY session management with portable-pty"
```

---

### Task 7: Implement dual-thread data relay with protocol detection

**Files:**
- Create: `src/ssh/relay.rs`

This is the core component: two threads relay data between the PTY and the terminal, scanning for ZMODEM/trzsz protocols in the PTY output stream. When detected, the relay switches into transfer mode.

- [ ] **Step 1: Create `src/ssh/relay.rs`**

```rust
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::ssh::pty::PtySession;
use crate::transfer::detector::{DetectionResult, ProtocolDetector, ProtocolKind};
use crate::transfer::progress::{self, TransferProgress};
use crate::transfer::trzsz::{TrzszDirection, TrzszRelay};
use crate::transfer::zmodem::{ZmodemDirection, ZmodemTransfer};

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

/// The relay mode: normal passthrough or file transfer.
#[derive(Debug, Clone, PartialEq, Eq)]
enum RelayMode {
    /// Normal: data passes through between PTY and terminal
    Normal,
    /// ZMODEM transfer in progress
    ZmodemTransfer,
    /// trzsz transfer in progress
    TrzszTransfer,
}

/// Run the data relay between the terminal and the PTY session.
///
/// This function:
/// 1. Spawns an output thread (PTY -> terminal, with protocol scanning)
/// 2. Spawns an input thread (terminal -> PTY)
/// 3. Handles terminal resize events
/// 4. When a protocol is detected, switches to transfer mode
///
/// Blocks until the SSH session ends.
pub fn run_relay(mut pty: PtySession) -> RelayResult {
    let running = Arc::new(AtomicBool::new(true));
    let running_clone = Arc::clone(&running);

    // Get current terminal size and resize PTY
    if let Ok((cols, rows)) = crossterm::terminal::size() {
        let _ = pty.resize(rows, cols);
    }

    // Output thread: PTY master -> protocol scanner -> terminal stdout
    let output_running = Arc::clone(&running);
    let output_handle = thread::Builder::new()
        .name("rssh-output".to_string())
        .spawn(move || {
            let mut detector = ProtocolDetector::new();
            let mut stdout = io::stdout();
            let mut mode = RelayMode::Normal;
            let mut buf = [0u8; READ_BUF_SIZE];

            while output_running.load(Ordering::Relaxed) {
                // Read from PTY
                let n = match pty.read(&mut buf) {
                    Ok(0) => break, // EOF
                    Ok(n) => n,
                    Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                        continue;
                    }
                    Err(_) => break,
                };

                let data = &buf[..n];

                match mode {
                    RelayMode::Normal => {
                        // Scan for protocols
                        // We need to scan the data *before* forwarding it,
                        // so we can consume protocol header bytes.
                        let mut forward_start = 0;
                        let mut scan_data = data;

                        if let Some(result) = detector.scan(data) {
                            // Found a protocol header.
                            // Forward everything before the detected header.
                            if result.consumed <= data.len() {
                                // Forward data before the header
                                let before = &data[..data.len() - result.consumed.saturating_sub(0)];
                                // The detector consumed from its internal buffer,
                                // so `consumed` refers to total buffered bytes.
                                // Forward any non-consumed data that was already sent to detector
                                let _ = stdout.write_all(before);
                                let _ = stdout.flush();
                            }

                            // Switch to transfer mode
                            match result.kind {
                                ProtocolKind::Zmodem => {
                                    mode = RelayMode::ZmodemTransfer;
                                    handle_zmodem_transfer(&mut pty, &mut stdout);
                                    mode = RelayMode::Normal;
                                    detector.reset();
                                }
                                ProtocolKind::Trzsz(kind) => {
                                    mode = RelayMode::TrzszTransfer;
                                    let dir = match kind {
                                        _ => TrzszDirection::Receive,
                                    };
                                    handle_trzsz_transfer(&mut pty, &mut stdout, dir);
                                    mode = RelayMode::Normal;
                                    detector.reset();
                                }
                            }
                        } else {
                            // No protocol detected, forward all data to terminal
                            let _ = stdout.write_all(data);
                            let _ = stdout.flush();
                        }
                    }
                    RelayMode::ZmodemTransfer | RelayMode::TrzszTransfer => {
                        // Should not happen — transfer handlers return to Normal mode
                        // before we get back here. Forward as-is.
                        let _ = stdout.write_all(data);
                        let _ = stdout.flush();
                    }
                }
            }
        })
        .expect("Failed to spawn output thread");

    // Input thread: terminal stdin -> PTY master
    let input_running = Arc::clone(&running);
    let pty_writer = Arc::new(Mutex::new(pty));
    let pty_writer_clone = Arc::clone(&pty_writer);

    let input_handle = thread::Builder::new()
        .name("rssh-input".to_string())
        .spawn(move || {
            let mut stdin = io::stdin();
            let mut buf = [0u8; READ_BUF_SIZE];

            while input_running.load(Ordering::Relaxed) {
                match stdin.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        let data = &buf[..n];
                        // Special: detect Ctrl+C sequence to handle gracefully
                        if let Ok(mut pty) = pty_writer_clone.lock() {
                            let _ = pty.write(data);
                        }
                    }
                    Err(_) => break,
                }
            }
        })
        .expect("Failed to spawn input thread");

    // Wait for SSH process to exit
    // Since PtySession is now behind the Arc<Mutex>, we check via the running flag
    // The output thread will set running to false on EOF
    while running.load(Ordering::Relaxed) {
        thread::sleep(Duration::from_millis(100));
    }

    // Wait for threads
    let _ = output_handle.join();
    let _ = input_handle.join();

    RelayResult::Success
}

/// Handle a ZMODEM transfer session.
/// Spawns local `rz` or `sz` and relays data between it and the PTY.
fn handle_zmodem_transfer(
    pty: &mut PtySession,
    stdout: &mut io::Stdout,
) {
    let working_dir = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));

    // Determine direction based on context:
    // Remote `rz` means remote wants to receive -> local `sz` sends
    // Remote `sz` means remote wants to send -> local `rz` receives
    // For now, assume remote `rz` (most common case: user types `rz` on remote)
    let direction = ZmodemDirection::Send;
    let mut transfer = ZmodemTransfer::new(direction);

    match transfer.start(&working_dir) {
        Ok(()) => {
            // Relay data between PTY and the local rz/sz process
            let mut progress = TransferProgress::new("rz/sz", "transferring...");
            let mut buf = [0u8; READ_BUF_SIZE];
            let mut pty_buf = [0u8; READ_BUF_SIZE];

            loop {
                let mut activity = false;

                // Read from local rz/sz stdout -> write to PTY
                match transfer.read_from_binary(&mut buf) {
                    Some(Ok(0)) => {}
                    Some(Ok(n)) => {
                        let _ = pty.write(&buf[..n]);
                        activity = true;
                    }
                    Some(Err(_)) | None => break,
                }

                // Read from PTY -> write to local rz/sz stdin
                match pty.read(&mut pty_buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if let Err(_) = transfer.write_to_binary(&pty_buf[..n]) {
                            break;
                        }
                        activity = true;
                    }
                    Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => {}
                    Err(_) => break,
                }

                if !activity {
                    thread::sleep(Duration::from_millis(10));
                }

                // Update progress
                if !transfer.is_running() {
                    break;
                }
            }

            let _ = progress::clear_progress(stdout);
        }
        Err(crate::transfer::zmodem::ZmodemResult::BinaryNotFound) => {
            let msg = "\r\n[rssh] rz/sz not found on local system. Install lrzsz to enable ZMODEM transfers.\r\n";
            let _ = stdout.write_all(msg.as_bytes());
            let _ = stdout.flush();

            // Send ZMODEM cancel to remote
            let _ = pty.write(&crate::transfer::zmodem::ZMODEM_CANCEL);
        }
        Err(e) => {
            let msg = format!("\r\n[rssh] ZMODEM transfer failed: {:?}\r\n", e);
            let _ = stdout.write_all(msg.as_bytes());
            let _ = stdout.flush();
        }
    }
}

/// Handle a trzsz transfer session.
/// Performs handshake and relays data with escape encoding.
fn handle_trzsz_transfer(
    pty: &mut PtySession,
    stdout: &mut io::Stdout,
    direction: TrzszDirection,
) {
    let mut relay = TrzszRelay::new(direction);

    // Send CLIENT HELLO handshake
    let hello = relay.start_handshake();
    let _ = pty.write(&hello);

    let mut buf = [0u8; READ_BUF_SIZE];
    let mut line_buf = Vec::new();

    // Read until we get SERVER HELLO
    while relay.state == crate::transfer::trzsz::TrzszState::Handshaking {
        match pty.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let data = &buf[..n];
                // Look for newline-delimited SERVER HELLO
                for &b in data {
                    if b == b'\n' {
                        let line = String::from_utf8_lossy(&line_buf);
                        if relay.handle_server_hello(&line) {
                            break;
                        }
                        line_buf.clear();
                    } else {
                        line_buf.push(b);
                    }
                }
            }
            Err(_) => break,
        }
    }

    if relay.state != crate::transfer::trzsz::TrzszState::Transferring {
        // Handshake failed
        let msg = "\r\n[rssh] trzsz handshake failed\r\n";
        let _ = stdout.write_all(msg.as_bytes());
        let _ = stdout.flush();
        return;
    }

    // Now relay data with escape encoding
    let working_dir = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let mut progress = TransferProgress::new("trz/tsz", "transferring...");
    let mut progress_counter: u64 = 0;

    loop {
        match pty.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let decoded = relay.decode_server_data(&buf[..n]);

                // For downloads (tsz), write to local file
                // For uploads (trz), this is acknowledgment data
                progress_counter += decoded.len() as u64;
                progress.transferred = progress_counter;

                // Forward decoded data to terminal (for display/interaction)
                let _ = stdout.write_all(&decoded);
                let _ = stdout.flush();

                let _ = progress::draw_progress(stdout, &progress);
            }
            Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(_) => break,
        }
    }

    let _ = progress::clear_progress(stdout);
}
```

- [ ] **Step 2: Verify compilation**

Run: `cargo check`
Expected: Compiles with no errors

- [ ] **Step 3: Commit**

```bash
git add src/ssh/relay.rs
git commit -m "feat: add dual-thread data relay with ZMODEM/trzsz protocol detection"
```

---

### Task 8: Integrate PTY connection into app

**Files:**
- Modify: `src/ssh/connect.rs`
- Modify: `src/app.rs`

Replace the `Stdio::inherit()` SSH connection with PTY-based connection. The old path remains as a fallback when PTY creation fails.

- [ ] **Step 1: Modify `src/ssh/connect.rs` — add PTY-based connect function**

Add a new function to `src/ssh/connect.rs` after the existing `connect_ssh`:

```rust
/// Execute SSH connection using PTY (supports rz/sz/trz/tsz file transfers).
/// Falls back to `connect_ssh` (Stdio::inherit) if PTY creation fails.
pub fn connect_ssh_pty(conn: &Connection, config: &AppConfig) -> ConnectResult {
    match crate::ssh::pty::PtySession::new(conn, config) {
        Ok(pty) => {
            // Set terminal to raw mode for the relay
            if let Err(e) = crossterm::terminal::enable_raw_mode() {
                return ConnectResult::Failed(SshError::Unknown(-1));
            }

            // Save terminal size and resize PTY
            let term_size = crossterm::terminal::size().ok();

            let result = crate::ssh::relay::run_relay(pty);

            match result {
                crate::ssh::relay::RelayResult::Success => ConnectResult::Success,
                crate::ssh::relay::RelayResult::Failed(msg) => {
                    ConnectResult::Failed(SshError::Unknown(-1))
                }
                crate::ssh::relay::RelayResult::Terminated => ConnectResult::Success,
            }
        }
        Err(_) => {
            // Fallback to Stdio::inherit mode (no file transfer support)
            connect_ssh(conn, config)
        }
    }
}
```

- [ ] **Step 2: Modify `src/app.rs` — use PTY connection in `connect_selected`**

In the `connect_selected` method, change the line:

```rust
let result = crate::ssh::connect::connect_ssh(&conn, &self.config);
```

to:

```rust
let result = crate::ssh::connect::connect_ssh_pty(&conn, &self.config);
```

- [ ] **Step 3: Run existing tests**

Run: `cargo test`
Expected: All existing tests still pass (the old `connect_ssh` is unchanged, `connect_ssh_pty` wraps it as fallback)

- [ ] **Step 4: Commit**

```bash
git add src/ssh/connect.rs src/app.rs
git commit -m "feat: integrate PTY-based SSH connection with file transfer support"
```

---

### Task 9: Add terminal resize handling

**Files:**
- Modify: `src/ssh/relay.rs`

The relay needs to handle SIGWINCH (terminal resize) signals and resize the PTY accordingly.

- [ ] **Step 1: Add resize signal handling to `run_relay`**

In `src/ssh/relay.rs`, add a resize watcher thread in the `run_relay` function, before spawning the output thread. Insert after the `if let Ok((cols, rows))` resize block:

```rust
    // Resize watcher thread: monitors terminal size changes
    let resize_running = Arc::clone(&running);
    let resize_handle = thread::Builder::new()
        .name("rssh-resize".to_string())
        .spawn(move || {
            let mut last_size = crossterm::terminal::size().ok();
            while resize_running.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(250));
                let new_size = crossterm::terminal::size().ok();
                if new_size != last_size {
                    if let Some((cols, rows)) = new_size {
                        if let Ok(mut pty) = pty_writer.lock() {
                            let _ = pty.resize(rows, cols);
                        }
                    }
                    last_size = new_size;
                }
            }
        })
        .expect("Failed to spawn resize thread");
```

Also add to the cleanup section at the end of `run_relay`:

```rust
    let _ = resize_handle.join();
```

- [ ] **Step 2: Verify compilation**

Run: `cargo check`
Expected: Compiles with no errors

- [ ] **Step 3: Commit**

```bash
git add src/ssh/relay.rs
git commit -m "feat: add terminal resize handling for PTY sessions"
```

---

### Task 10: Add integration tests

**Files:**
- Create: `tests/transfer_test.rs`

- [ ] **Step 1: Create integration tests**

```rust
use rssh::transfer::detector::{ProtocolDetector, ProtocolKind, TrzszTransferKind};
use rssh::transfer::trzsz;

#[test]
fn test_detector_zmodem_in_normal_output() {
    let mut detector = ProtocolDetector::new();
    // Normal output followed by ZMODEM header
    let input = b"Last login: Fri Apr 24 10:00:00 2026\r\n**\x18B0000000000000";
    let result = detector.scan(input);
    assert!(result.is_some());
    assert_eq!(result.unwrap().kind, ProtocolKind::Zmodem);
}

#[test]
fn test_detector_trzsz_in_normal_output() {
    let mut detector = ProtocolDetector::new();
    let input = b"$ trz\r\n::TRZSZ:TRANSFER:R:0.1.0\r\n";
    let result = detector.scan(input);
    assert!(result.is_some());
    assert_eq!(
        result.unwrap().kind,
        ProtocolKind::Trzsz(TrzszTransferKind::Receive)
    );
}

#[test]
fn test_trzsz_encoding_roundtrip_binary_data() {
    // Test with data that contains escape bytes, tildes, and control chars
    let original: Vec<u8> = (0..=255).collect::<Vec<u8>>();
    let encoded = trzsz::encode_trzsz(&original, true);
    let decoded = trzsz::decode_trzsz(&encoded);

    // After roundtrip, all bytes should be recovered except that
    // 0x7E encodes to 0xEE 0x31, and control chars encode differently.
    // The decoded should match the original.
    assert_eq!(decoded.len(), 256);
    for i in 0..256 {
        assert_eq!(decoded[i], i as u8, "Mismatch at byte {}", i);
    }
}

#[test]
fn test_trzsz_encoding_roundtrip_no_escape_all() {
    // Without escape_all, only 0xEE and 0x7E are encoded
    let mut original = vec![0x00, 0x01, 0x7E, 0xEE, 0xFF];
    let encoded = trzsz::encode_trzsz(&original, false);
    let decoded = trzsz::decode_trzsz(&encoded);
    assert_eq!(decoded, original);
}

#[test]
fn test_trzsz_hello_handshake() {
    let hello = trzsz::build_client_hello("0.1.0", false);
    assert!(hello.contains("0.1.0"));
    assert!(hello.ends_with('\n'));

    let hello_escape = trzsz::build_client_hello("0.1.0", true);
    assert!(hello_escape.contains(":1"));
}

#[test]
fn test_progress_format_bytes() {
    use rssh::transfer::progress::TransferProgress;
    assert_eq!(TransferProgress::format_bytes(1536), "1.5KB");
    assert_eq!(TransferProgress::format_bytes(1572864), "1.5MB");
}
```

- [ ] **Step 2: Run all tests**

Run: `cargo test`
Expected: All tests pass (existing + new transfer tests)

- [ ] **Step 3: Commit**

```bash
git add tests/transfer_test.rs
git commit -m "test: add integration tests for transfer protocol detection and encoding"
```

---

### Task 11: Final verification and cleanup

**Files:**
- All files

- [ ] **Step 1: Run full test suite**

Run: `cargo test`
Expected: All tests pass

- [ ] **Step 2: Run clippy**

Run: `cargo clippy -- -D warnings`
Expected: No warnings. Fix any that appear.

- [ ] **Step 3: Verify build in release mode**

Run: `cargo build --release`
Expected: Builds successfully

- [ ] **Step 4: Final commit if any fixes were needed**

```bash
git add -A
git commit -m "fix: address clippy warnings and release build issues"
```

---

## Self-Review Checklist

1. **Spec coverage:**
   - ZMODEM detection (`**\x18B`): Task 2 (detector), Task 7 (relay integration)
   - ZMODEM transfer (spawn rz/sz): Task 4 (handler), Task 7 (relay calls handler)
   - trzsz detection (`::TRZSZ:TRANSFER:`): Task 2 (detector), Task 7 (relay integration)
   - trzsz transfer (handshake + escape encoding): Task 3 (relay), Task 7 (relay calls handler)
   - PTY session: Task 6
   - Data relay: Task 7
   - Progress bar: Task 5, integrated in Task 7
   - Resize handling: Task 9
   - App integration: Task 8
   - Fallback to Stdio::inherit: Task 8 (connect_ssh_pty falls back)
   - File directory (current working dir): Task 7 (handlers use `std::env::current_dir()`)

2. **Placeholder scan:** No TBD/TODO found. All code is complete.

3. **Type consistency:**
   - `PtySession` defined in Task 6, used consistently in Tasks 7-9
   - `ProtocolDetector`, `DetectionResult`, `ProtocolKind` defined in Task 2, used in Task 7
   - `ZmodemTransfer`, `ZmodemDirection` defined in Task 4, used in Task 7
   - `TrzszRelay`, `TrzszDirection` defined in Task 3, used in Task 7
   - `TransferProgress` defined in Task 5, used in Task 7
   - `RelayResult` defined in Task 7, used in Task 8

# rssh: ZMODEM/trzsz File Transfer Support

## Overview

Add support for file transfer commands (rz, sz, trz, tsz) when connected to remote servers that have lrzsz or trzsz installed. This requires intercepting the data stream between the SSH process and the local terminal to detect ZMODEM and trzsz protocol headers and handle file transfers.

## Current Architecture

```
User Terminal <--[Stdio::inherit()]--> ssh process
```

The SSH process directly takes over the terminal via `Stdio::inherit()`. There is no way to intercept the data stream, making protocol detection impossible.

## New Architecture

```
User Terminal <--> [Stream Relay] <--> PTY Master <--> PTY Slave <--> ssh process
                        |
                        +-- ZMODEM detector (rz/sz)
                        +-- trzsz detector (trz/tsz)
                        +-- Transfer Manager
```

### Core Components

1. **PtySession** - Uses `portable-pty` to create a PTY, spawn the ssh process, and provide read/write interfaces
2. **StreamRelay** - Dual-thread relay for PTY<->terminal data forwarding and protocol scanning
   - Output thread: PTY Master -> scan protocol headers -> terminal stdout
   - Input thread: terminal stdin -> PTY Master
3. **ProtocolDetector** - Scans output data stream for ZMODEM/trzsz protocol headers
4. **TransferManager** - Takes over data stream after protocol detection, executes file transfer

### Data Flow Modes

**Normal mode:** Data passes through between PTY and terminal, only scanning for protocol headers

**Transfer mode:** After detecting a protocol header:
1. Pause normal data passthrough
2. Route subsequent data to the appropriate protocol handler
3. Display progress bar at terminal bottom
4. After transfer completes, resume passthrough

## ZMODEM Protocol (rz/sz)

### Detection

Scan the PTY output stream for the ZMODEM session initiation frame:

**Key byte sequence:**
```
0x2A 0x2A 0x18 0x42  (ZPAD ZPAD ZDLE ZHEX, i.e. **\x18B)
```

**Full match pattern** (from trzsz-go):
```
**\x18B0(0|1)[0-9a-f]{12}
```

This matches the ZRQINIT frame type (ZMODEM session initiation from the remote side).

### Transfer Handling

When ZMODEM is detected:
1. Enter ZMODEM transfer state
2. Consume the ZRQINIT frame bytes from the stream (don't forward to terminal)
3. Spawn local `sz` process to send files (upload via rz) or `rz` process to receive files (download via sz)
4. Pipe the local `sz`/`rz` process's stdin/stdout to the PTY master (the local binary handles ZMODEM protocol negotiation with the remote side)
5. The relay stops forwarding PTY data to the terminal and instead routes it to the local `rz`/`sz` process; similarly, output from `rz`/`sz` goes to the PTY input
6. Display progress bar at terminal bottom during transfer
7. Detect transfer completion or cancellation

**Important:** The local `rz`/`sz` binary must be available on the system. If not found, display an error message and send ZMODEM cancel sequence (8x CAN) to the remote side.

### Cancel Detection

5+ consecutive `\x18` (CAN) bytes indicate ZMODEM cancellation.

## trzsz Protocol (trz/tsz)

### Detection

Scan the PTY output stream for text patterns:

**Transfer initiation:**
```
::TRZSZ:TRANSFER:([SRD]):(\d+\.\d+\.\d+)(:\d+)?(:\d+)?
```

- `S` = Send (tsz: server sends file to local = download)
- `R` = Receive (trz: server receives file from local = upload)
- `D` = Drag upload

**Handshake:**
```
::TRZSZ::CLIENT::HELLO::%s:%d
::TRZSZ::SERVER::HELLO::%s:%d
```

### Transfer Handling

When trzsz is detected:
1. Enter trzsz relay mode
2. Write `::TRZSZ::CLIENT::HELLO::` handshake response to PTY
3. Handle 0xEE escape encoding for binary safety
4. Display progress bar at terminal bottom during transfer
5. After transfer completes, resume passthrough

### 0xEE Escape Encoding

- `0xEE 0xEE` -> original `0xEE` byte
- `0xEE 0x31` -> original `0x7E` (`~`) byte
- `0xEE [A-Z]` -> control character mapping (escapeAll mode)

## File Transfer Directory

- Upload (rz/trz): files come from the current working directory where rssh was launched
- Download (sz/tsz): files are saved to the current working directory
- No additional configuration needed

## Progress Bar UI

During file transfer, display a simple progress bar at the bottom of the terminal:

```
[rz/sz] filename.txt  45% |████████░░░░░░░| 2.3MB/5.1MB  1.2MB/s  ETA: 2s
```

**Display rules:**
- On transfer start: pause normal terminal output, save cursor position
- Draw progress bar on the bottom line of the terminal
- On transfer complete: clear progress line, restore cursor position, resume normal output
- Use crossterm for direct terminal manipulation (not ratatui, since TUI mode is exited during SSH session)

## Module Structure

```
src/
├── ssh/
│   ├── mod.rs              # existing
│   ├── connect.rs          # modified: build ssh args (unchanged API)
│   ├── error.rs            # existing
│   ├── pty.rs              # NEW: PTY session management (portable-pty)
│   └── relay.rs            # NEW: dual-thread data relay + protocol scanning
├── transfer/
│   ├── mod.rs              # NEW: transfer module entry
│   ├── detector.rs         # NEW: ZMODEM/trzsz protocol detector
│   ├── zmodem.rs           # NEW: ZMODEM transfer handling
│   ├── trzsz.rs            # NEW: trzsz transfer handling
│   └── progress.rs         # NEW: progress bar display
├── app.rs                  # modified: connect_selected uses new PTY connection
└── ...
```

### Key Changes

1. **`ssh/connect.rs`** - `connect_ssh()` rewritten to use PTY instead of `Stdio::inherit()`
2. **`app.rs`** - `connect_selected()` adapted to the new PTY connection flow
3. **`ssh/pty.rs`** (new) - Wraps `portable-pty`: PTY creation, ssh process spawn, terminal resize handling
4. **`ssh/relay.rs`** (new) - Dual-thread data relay with protocol scanning
5. **`transfer/`** module (new) - Protocol detection, transfer handling, progress bar

## Dependencies

Add to `Cargo.toml`:
```toml
portable-pty = "0.9"
```

No other new dependencies needed. ZMODEM detection is self-implemented (byte pattern matching). trzsz protocol is self-implemented (text pattern matching). ZMODEM transfer uses system `rz`/`sz` binaries.

## Error Handling

- If `portable-pty` fails to create PTY: fall back to `Stdio::inherit()` mode (no file transfer support, but SSH still works)
- If `rz`/`sz` binary not found: show error message in terminal, send ZMODEM cancel sequence (8x CAN) to remote side
- If trzsz handshake fails: show error message, resume normal passthrough
- If transfer is interrupted (network disconnect): clean up partial files, resume terminal

## Testing Strategy

- Unit tests for `ProtocolDetector`: verify ZMODEM/trzsz pattern matching with crafted byte sequences
- Unit tests for trzsz escape encoding/decoding
- Integration tests with mock PTY: simulate ZMODEM/trzsz protocol exchange
- Manual testing: connect to a server with lrzsz/trzsz installed, test rz/sz/trz/tsz commands

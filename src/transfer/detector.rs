use std::collections::VecDeque;

/// Kind of file transfer protocol detected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtocolKind {
    /// ZMODEM protocol.
    Zmodem,
    /// trzsz protocol.
    Trzsz(TrzszTransferKind),
}

/// Kind of trzsz transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrzszTransferKind {
    /// Receive file(s) from remote.
    Receive,
    /// Send file(s) to remote.
    Send,
    /// Drag and drop file(s) to remote.
    Drag,
}

/// Result of protocol detection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DetectionResult {
    /// Kind of protocol detected.
    pub kind: ProtocolKind,
    /// Number of bytes consumed from the input buffer.
    pub consumed: usize,
}

/// Detect file transfer protocol headers in a byte stream.
#[derive(Debug, Default)]
pub struct ProtocolDetector {
    buffer: VecDeque<u8>,
}

impl ProtocolDetector {
    /// Create a new protocol detector.
    pub fn new() -> Self {
        Self::default()
    }

    /// Reset the detector state, clearing any buffered partial matches.
    pub fn reset(&mut self) {
        self.buffer.clear();
    }

    /// Scan the input buffer for protocol headers.
    pub fn scan(&mut self, input: &[u8]) -> Option<DetectionResult> {
        // Add new data to buffer
        self.buffer.extend(input);

        // Try to detect any protocol
        let result = self.detect_any();

        if result.is_some() {
            return result;
        }

        // Trim buffer to discard bytes that can't be part of any header
        self.trim_buffer();

        None
    }

    /// Try to detect any supported protocol header in the buffer.
    fn detect_any(&mut self) -> Option<DetectionResult> {
        // Try trzsz detection first
        if let Some(result) = self.detect_trzsz() {
            return Some(result);
        }

        // Try ZMODEM detection
        if let Some(result) = self.detect_zmodem() {
            return Some(result);
        }

        None
    }

    /// Detect trzsz protocol headers.
    fn detect_trzsz(&mut self) -> Option<DetectionResult> {
        let buffer = &mut self.buffer;
        let buffer_slice = buffer.make_contiguous();

        // Check for trzsz send header
        if buffer_slice.starts_with(b"::TRZSZ:TRANSFER:S:") {
            let consumed = b"::TRZSZ:TRANSFER:S:".len();
            self.buffer.drain(0..consumed);
            return Some(DetectionResult {
                kind: ProtocolKind::Trzsz(TrzszTransferKind::Send),
                consumed,
            });
        }

        // Check for trzsz receive header
        if buffer_slice.starts_with(b"::TRZSZ:TRANSFER:R:") {
            let consumed = b"::TRZSZ:TRANSFER:R:".len();
            self.buffer.drain(0..consumed);
            return Some(DetectionResult {
                kind: ProtocolKind::Trzsz(TrzszTransferKind::Receive),
                consumed,
            });
        }

        // Check for trzsz drag header
        if buffer_slice.starts_with(b"::TRZSZ:TRANSFER:D:") {
            let consumed = b"::TRZSZ:TRANSFER:D:".len();
            self.buffer.drain(0..consumed);
            return Some(DetectionResult {
                kind: ProtocolKind::Trzsz(TrzszTransferKind::Drag),
                consumed,
            });
        }

        None
    }

    /// Detect ZMODEM protocol headers.
    fn detect_zmodem(&mut self) -> Option<DetectionResult> {
        let buffer = &mut self.buffer;
        let buffer_slice = buffer.make_contiguous();

        // Look for ZPAD ZPAD ZDLE ZHEX
        // ZPAD = 0x2a (**), ZDLE = 0x18, ZHEX = 0x42 (B)
        if buffer_slice.len() < 5 {
            return None;
        }

        let mut i = 0;
        while i <= buffer_slice.len() - 5 {
            // Look for start of ZMODEM header: **\x18B0
            if buffer_slice[i] == b'*'
                && buffer_slice[i + 1] == b'*'
                && buffer_slice[i + 2] == 0x18
                && buffer_slice[i + 3] == b'B'
                && buffer_slice[i + 4] == b'0'
            {
                // Found possible start
                i += 5;

                // Now look for (0|1) followed by hex digits
                if i >= buffer_slice.len() {
                    return None; // Need more data
                }

                if buffer_slice[i] != b'0' && buffer_slice[i] != b'1' {
                    i += 1;
                    continue;
                }

                // Collect all hex digits after (0|1)
                let mut j = i + 1;
                while j < buffer_slice.len()
                    && (buffer_slice[j].is_ascii_hexdigit() || buffer_slice[j] == b',')
                {
                    j += 1;
                }

                // We have at least one hex digit after (0|1)
                if j > i + 1 {
                    let consumed = j;
                    self.buffer.drain(0..consumed);
                    return Some(DetectionResult {
                        kind: ProtocolKind::Zmodem,
                        consumed,
                    });
                }
            }
            i += 1;
        }

        None
    }

    /// Trim the buffer to discard bytes that can't be part of any protocol header.
    fn trim_buffer(&mut self) {
        // The minimum possible header length is 5 bytes for ZMODEM and more for trzsz.
        // Let's keep a reasonable number of bytes that could contain a partial match.
        const MAX_HEADER_LENGTH: usize = 30; // Should cover all possible header prefixes

        if self.buffer.len() > MAX_HEADER_LENGTH {
            let to_keep = MAX_HEADER_LENGTH;
            let to_remove = self.buffer.len() - to_keep;
            self.buffer.drain(0..to_remove);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_detect_zmodem_full_header() {
        let mut detector = ProtocolDetector::new();
        let data = b"**\x18B01abc123,xyz";
        let result = detector.scan(data);
        assert!(result.is_some());
        let result = result.unwrap();
        assert_eq!(result.kind, ProtocolKind::Zmodem);
        // Check that we consumed at least the prefix
        assert!(result.consumed >= b"**\x18B01".len());
    }

    #[test]
    fn test_detect_zmodem_split_reads() {
        let mut detector = ProtocolDetector::new();
        assert_eq!(detector.scan(b"**"), None);
        assert_eq!(detector.scan(b"\x18"), None);
        assert_eq!(detector.scan(b"B01"), None);
        let result = detector.scan(b"abc,");
        assert!(result.is_some());
        let result = result.unwrap();
        assert_eq!(result.kind, ProtocolKind::Zmodem);
        // Check that we consumed at least the prefix
        assert!(result.consumed >= b"**\x18B01abc,".len()); // Let's count: "**\x18B01abc," is 10 bytes
    }

    #[test]
    fn test_detect_trzsz_send() {
        let mut detector = ProtocolDetector::new();
        let data = b"::TRZSZ:TRANSFER:S:test.txt:123";
        assert_eq!(
            detector.scan(data),
            Some(DetectionResult {
                kind: ProtocolKind::Trzsz(TrzszTransferKind::Send),
                consumed: b"::TRZSZ:TRANSFER:S:".len(),
            })
        );
    }

    #[test]
    fn test_detect_trzsz_receive() {
        let mut detector = ProtocolDetector::new();
        let data = b"::TRZSZ:TRANSFER:R:test.txt:123";
        assert_eq!(
            detector.scan(data),
            Some(DetectionResult {
                kind: ProtocolKind::Trzsz(TrzszTransferKind::Receive),
                consumed: b"::TRZSZ:TRANSFER:R:".len(),
            })
        );
    }

    #[test]
    fn test_detect_trzsz_drag() {
        let mut detector = ProtocolDetector::new();
        let data = b"::TRZSZ:TRANSFER:D:test.txt:123";
        assert_eq!(
            detector.scan(data),
            Some(DetectionResult {
                kind: ProtocolKind::Trzsz(TrzszTransferKind::Drag),
                consumed: b"::TRZSZ:TRANSFER:D:".len(),
            })
        );
    }

    #[test]
    fn test_no_false_positive() {
        let mut detector = ProtocolDetector::new();
        let data = b"hello world ** this is not a header";
        assert_eq!(detector.scan(data), None);
        // Should have trimmed buffer to last MAX_HEADER_LENGTH bytes
        assert!(detector.buffer.len() <= 30);
    }

    #[test]
    fn test_asterisks_dont_trigger() {
        let mut detector = ProtocolDetector::new();
        let data = b"** other data";
        assert_eq!(detector.scan(data), None);
    }

    #[test]
    fn test_reset_clears_state() {
        let mut detector = ProtocolDetector::new();
        assert_eq!(detector.scan(b"::TRZ"), None);
        assert!(!detector.buffer.is_empty());
        detector.reset();
        assert!(detector.buffer.is_empty());
    }
}

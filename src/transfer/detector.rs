use std::collections::VecDeque;

/// Kind of file transfer protocol detected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtocolKind {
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

        // Try to detect trzsz
        let result = self.detect_trzsz();

        if result.is_none() {
            // Trim buffer to discard bytes that can't be part of any header
            self.trim_buffer();
        }

        result
    }

    /// Detect trzsz protocol headers.
    fn detect_trzsz(&mut self) -> Option<DetectionResult> {
        let buffer_slice = self.buffer.make_contiguous();

        let prefixes: &[(&[u8], TrzszTransferKind)] = &[
            (b"::TRZSZ:TRANSFER:S:", TrzszTransferKind::Send),
            (b"::TRZSZ:TRANSFER:R:", TrzszTransferKind::Receive),
            (b"::TRZSZ:TRANSFER:D:", TrzszTransferKind::Drag),
        ];

        for (prefix, kind) in prefixes {
            // Search for prefix anywhere in the buffer
            if let Some(pos) = buffer_slice.windows(prefix.len()).position(|w| w == *prefix) {
                // Consume everything from the start through the prefix
                let consumed = pos + prefix.len();
                self.buffer.drain(0..consumed);
                return Some(DetectionResult {
                    kind: ProtocolKind::Trzsz(*kind),
                    consumed,
                });
            }
        }

        None
    }

    /// Trim the buffer to discard bytes that can't be part of any protocol header.
    fn trim_buffer(&mut self) {
        const MAX_HEADER_LENGTH: usize = 30;

        if self.buffer.len() > MAX_HEADER_LENGTH {
            let to_remove = self.buffer.len() - MAX_HEADER_LENGTH;
            self.buffer.drain(0..to_remove);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

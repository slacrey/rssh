use rssh::transfer::detector::{ProtocolDetector, ProtocolKind, TrzszTransferKind};
use rssh::transfer::trzsz;
use rssh::transfer::progress::TransferProgress;

#[test]
fn test_detector_zmodem_in_normal_output() {
    let mut detector = ProtocolDetector::new();
    let input = b"Last login: Fri Apr 24 10:00:00 2026\r\n**\x18B01abc123,xyz";
    let result = detector.scan(input);
    assert!(result.is_some());
    assert_eq!(result.unwrap().kind, ProtocolKind::Zmodem);
}

#[test]
fn test_detector_trzsz_in_normal_output() {
    let mut detector = ProtocolDetector::new();
    let input = b"$ trz\r\n::TRZSZ:TRANSFER:R:test.txt:123";
    let result = detector.scan(input);
    assert!(result.is_some());
    assert_eq!(
        result.unwrap().kind,
        ProtocolKind::Trzsz(TrzszTransferKind::Receive)
    );
}

#[test]
fn test_trzsz_encoding_roundtrip_no_escape_all() {
    // Without escape_all, only 0xEE and 0x7E are encoded
    let mut original = vec![0x00, 0x01, 0x7E, 0xEE, 0xFF];
    let encoded = trzsz::encode_trzsz(&original, false);
    let decoded = trzsz::decode_trzsz(&encoded).unwrap();
    assert_eq!(decoded, original);
}

#[test]
fn test_trzsz_encoding_roundtrip_with_escape_all() {
    // With escape_all, control chars 0x00-0x19 and 0x7F are encoded
    let mut original: Vec<u8> = Vec::new();
    // Printable ASCII range (safe for roundtrip)
    original.extend_from_slice(b"Hello World\x7E\xEE\xFF");
    // Specific control chars that map cleanly to A-Z range (0x00-0x19)
    original.extend_from_slice(&[0x00, 0x01, 0x02, 0x19, 0x7F]);
    let encoded = trzsz::encode_trzsz(&original, true);
    let decoded = trzsz::decode_trzsz(&encoded).unwrap();
    assert_eq!(decoded, original);
}

#[test]
fn test_trzsz_hello_handshake() {
    let hello = trzsz::build_client_hello("1.1.0", false);
    let hello_str = String::from_utf8(hello).unwrap();
    assert!(hello_str.contains("1.1.0"));
    assert!(hello_str.ends_with('\n'));

    let hello_escape = trzsz::build_client_hello("1.1.0", true);
    let hello_escape_str = String::from_utf8(hello_escape).unwrap();
    assert!(hello_escape_str.contains(":1"));
}

#[test]
fn test_progress_format_bytes() {
    assert_eq!(TransferProgress::format_bytes(1536), "1.5KB");
    assert_eq!(TransferProgress::format_bytes(1572864), "1.5MB");
}

#[test]
fn test_zmodem_cancel_sequence() {
    use rssh::transfer::zmodem::ZMODEM_CANCEL;
    assert_eq!(ZMODEM_CANCEL.len(), 8);
    assert!(ZMODEM_CANCEL.iter().all(|&b| b == 0x18));
}

#[test]
fn test_zmodem_directions() {
    use rssh::transfer::zmodem::{ZmodemDirection, ZmodemTransfer};
    let mut send = ZmodemTransfer::new(ZmodemDirection::Send);
    let mut recv = ZmodemTransfer::new(ZmodemDirection::Receive);
    // Just verify construction works
    assert!(!send.is_running());
    assert!(!recv.is_running());
}

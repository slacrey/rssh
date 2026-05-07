use rssh::transfer::detector::{ProtocolDetector, ProtocolKind, TrzszTransferKind};
use rssh::transfer::trzsz;
use rssh::transfer::progress::TransferProgress;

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
    let original = vec![0x00, 0x01, 0x7E, 0xEE, 0xFF];
    let encoded = trzsz::encode_trzsz(&original, false);
    let decoded = trzsz::decode_trzsz(&encoded).unwrap();
    assert_eq!(decoded, original);
}

#[test]
fn test_trzsz_encoding_roundtrip_with_escape_all() {
    let mut original: Vec<u8> = Vec::new();
    original.extend_from_slice(b"Hello World\x7E\xEE\xFF");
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

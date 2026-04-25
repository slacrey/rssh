#![allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrzszDirection {
    Receive,
    Send,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrzszState {
    Idle,
    Handshaking,
    Transferring,
    Done,
}

#[derive(Debug)]
pub struct TrzszRelay {
    #[allow(dead_code)]
    direction: TrzszDirection,
    state: TrzszState,
    version: String,
    escape_all: bool,
    buffer: Vec<u8>,
}

impl TrzszRelay {
    pub fn new(direction: TrzszDirection) -> Self {
        Self {
            direction,
            state: TrzszState::Idle,
            version: String::from("1.1.0"),
            escape_all: false,
            buffer: Vec::new(),
        }
    }

    pub fn start_handshake(&mut self) -> Vec<u8> {
        self.state = TrzszState::Handshaking;
        build_client_hello(&self.version, self.escape_all)
    }

    pub fn decode_server_data(&mut self, data: &[u8]) -> Result<Vec<u8>, String> {
        let decoded = decode_trzsz(data)?;
        self.buffer.extend(decoded);

        if self.state == TrzszState::Handshaking {
            if let Some(msg) = self.buffer.split(|&b| b == b'\n').next() {
                if !msg.is_empty() {
                    if let Some((version, escape_all)) = parse_hello(&String::from_utf8_lossy(msg)) {
                        self.version = version;
                        self.escape_all = escape_all;
                        self.state = TrzszState::Transferring;
                        let consumed = msg.len() + 1;
                        self.buffer.drain(0..consumed);
                    }
                }
            }
        }

        Ok(self.buffer.clone())
    }

    pub fn encode_client_data(&mut self, data: &[u8]) -> Vec<u8> {
        encode_trzsz(data, self.escape_all)
    }

    pub fn handle_server_hello(&mut self, msg: &str) -> Result<(), String> {
        if let Some((version, escape_all)) = parse_hello(msg) {
            self.version = version;
            self.escape_all = escape_all;
            self.state = TrzszState::Transferring;
            Ok(())
        } else {
            Err("Invalid server hello".into())
        }
    }

    pub fn state(&self) -> TrzszState {
        self.state
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn escape_all(&self) -> bool {
        self.escape_all
    }
}

impl Default for TrzszRelay {
    fn default() -> Self {
        Self::new(TrzszDirection::Receive)
    }
}

pub fn encode_trzsz(data: &[u8], escape_all: bool) -> Vec<u8> {
    let mut result = Vec::with_capacity(data.len());

    for &byte in data {
        match byte {
            0xEE => {
                result.push(0xEE);
                result.push(0xEE);
            }
            0x7E => {
                result.push(0xEE);
                result.push(0x31);
            }
            0x7F if escape_all => {
                // DEL: encode as 0xEE + 'l' (following trzsz-go convention)
                result.push(0xEE);
                result.push(b'l');
            }
            // Control chars 0x00-0x19 map to 0xEE + 'A'-'Z'
            // (0x1A-0x1F are NOT escaped as they'd fall outside A-Z range)
            b if escape_all && b <= 0x19 && b != b'\n' && b != b'\r' => {
                result.push(0xEE);
                result.push(b'A' + b);
            }
            _ => {
                result.push(byte);
            }
        }
    }

    result
}

pub fn decode_trzsz(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut result = Vec::with_capacity(data.len());
    let mut i = 0;

    while i < data.len() {
        match data[i] {
            0xEE if i + 1 < data.len() => {
                let next = data[i + 1];
                match next {
                    0xEE => {
                        result.push(0xEE);
                        i += 2;
                    }
                    0x31 => {
                        result.push(0x7E);
                        i += 2;
                    }
                    b'l' => {
                        // DEL (0x7F)
                        result.push(0x7F);
                        i += 2;
                    }
                    b if b.is_ascii_uppercase() => {
                        result.push(b - b'A');
                        i += 2;
                    }
                    _ => {
                        // Unknown escape — pass through the 0xEE literally
                        result.push(0xEE);
                        i += 1;
                    }
                }
            }
            0xEE => {
                // Incomplete escape at end — pass through
                result.push(0xEE);
                i += 1;
            }
            b => {
                result.push(b);
                i += 1;
            }
        }
    }

    Ok(result)
}

pub fn build_client_hello(version: &str, escape_all: bool) -> Vec<u8> {
    format!("::TRZSZ::CLIENT::HELLO::<{}>:{}", version, if escape_all { 1 } else { 0 }).as_bytes()
        .iter()
        .copied()
        .chain(std::iter::once(b'\n'))
        .collect()
}

pub fn build_server_hello(version: &str, escape_all: bool) -> Vec<u8> {
    format!("::TRZSZ::SERVER::HELLO::<{}>:{}", version, if escape_all { 1 } else { 0 }).as_bytes()
        .iter()
        .copied()
        .chain(std::iter::once(b'\n'))
        .collect()
}

pub fn parse_hello(msg: &str) -> Option<(String, bool)> {
    let prefixes = [
        "::TRZSZ::CLIENT::HELLO::<",
        "::TRZSZ::SERVER::HELLO::<",
    ];

    for prefix in prefixes.iter() {
        if let Some(suffix) = msg.strip_prefix(prefix) {
            if let Some((version, escape_part)) = suffix.split_once('>') {
                if let Some(escape_str) = escape_part.strip_prefix(':') {
                    let escape_str = escape_str.trim_end();
                    let escape_all = escape_str.parse::<i32>().ok()? == 1;
                    return Some((version.to_string(), escape_all));
                }
            }
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_escape_byte() {
        assert_eq!(encode_trzsz(&[0xEE], false), vec![0xEE, 0xEE]);
    }

    #[test]
    fn encode_tilde() {
        assert_eq!(encode_trzsz(&[0x7E], false), vec![0xEE, 0x31]);
    }

    #[test]
    fn encode_escape_all() {
        assert_eq!(encode_trzsz(&[0x01], true), vec![0xEE, b'A' + 0x01]);
    }

    #[test]
    fn encode_preserves_newline() {
        assert_eq!(encode_trzsz(&[b'\n'], true), vec![b'\n']);
        assert_eq!(encode_trzsz(&[b'\r'], true), vec![b'\r']);
    }

    #[test]
    fn decode_escape_byte() {
        assert_eq!(decode_trzsz(&[0xEE, 0xEE]).unwrap(), vec![0xEE]);
    }

    #[test]
    fn decode_tilde() {
        assert_eq!(decode_trzsz(&[0xEE, 0x31]).unwrap(), vec![0x7E]);
    }

    #[test]
    fn decode_control_char() {
        assert_eq!(decode_trzsz(&[0xEE, b'A' + 0x01]).unwrap(), vec![0x01]);
    }

    #[test]
    fn roundtrip_with_escape_all() {
        let data = b"Hello\x01World\x7E!\xEE";
        let encoded = encode_trzsz(data, true);
        let decoded = decode_trzsz(&encoded).unwrap();
        assert_eq!(decoded, data);
    }

    #[test]
    fn roundtrip_without_escape_all() {
        let data = b"Hello\nWorld~\xEE!";
        let encoded = encode_trzsz(data, false);
        let decoded = decode_trzsz(&encoded).unwrap();
        assert_eq!(decoded, data);
    }

    #[test]
    fn client_hello_format() {
        let hello = build_client_hello("1.1.0", false);
        let hello_str = String::from_utf8(hello).unwrap();
        assert!(hello_str.contains("::TRZSZ::CLIENT::HELLO::<1.1.0>:0"));
        assert!(hello_str.ends_with('\n'));
    }

    #[test]
    fn client_hello_escape_all() {
        let hello = build_client_hello("1.1.0", true);
        let hello_str = String::from_utf8(hello).unwrap();
        assert!(hello_str.contains("::TRZSZ::CLIENT::HELLO::<1.1.0>:1"));
        assert!(hello_str.ends_with('\n'));
    }

    #[test]
    fn server_hello_format() {
        let hello = build_server_hello("1.1.0", false);
        let hello_str = String::from_utf8(hello).unwrap();
        assert!(hello_str.contains("::TRZSZ::SERVER::HELLO::<1.1.0>:0"));
        assert!(hello_str.ends_with('\n'));
    }

    #[test]
    fn parse_client_hello() {
        let hello = "::TRZSZ::CLIENT::HELLO::<1.2.3>:1";
        let (version, escape_all) = parse_hello(hello).unwrap();
        assert_eq!(version, "1.2.3");
        assert!(escape_all);
    }

    #[test]
    fn parse_server_hello() {
        let hello = "::TRZSZ::SERVER::HELLO::<2.0.0>:0";
        let (version, escape_all) = parse_hello(hello).unwrap();
        assert_eq!(version, "2.0.0");
        assert!(!escape_all);
    }

    #[test]
    fn relay_handshake() {
        let mut relay = TrzszRelay::new(TrzszDirection::Receive);
        assert_eq!(relay.state(), TrzszState::Idle);

        let _ = relay.start_handshake();
        assert_eq!(relay.state(), TrzszState::Handshaking);

        let server_hello = build_server_hello("1.1.0", true);
        let _ = relay.decode_server_data(&server_hello).unwrap();
        assert_eq!(relay.state(), TrzszState::Transferring);
        assert_eq!(relay.version(), "1.1.0");
        assert!(relay.escape_all());
    }

    #[test]
    fn decode_incomplete_escape() {
        // Incomplete escape at end is passed through literally
        let result = decode_trzsz(&[0xEE]).unwrap();
        assert_eq!(result, vec![0xEE]);
    }

    #[test]
    fn decode_invalid_escape() {
        // Unknown escape sequence passes 0xEE through, then decodes 0xFF normally
        let result = decode_trzsz(&[0xEE, 0xFF]).unwrap();
        assert_eq!(result, vec![0xEE, 0xFF]);
    }
}

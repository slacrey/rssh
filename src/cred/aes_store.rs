#![allow(dead_code)]
use aes_gcm::{
    aead::{Aead, AeadCore, KeyInit, OsRng},
    Aes256Gcm, Nonce,
};
use base64::{prelude::BASE64_STANDARD, Engine};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use crate::config::loader::{atomic_write, AppError};

const SALT_SIZE: usize = 16;
const NONCE_SIZE: usize = 12;
const KEY_SIZE: usize = 32;

/// AES 凭据文件格式：base64(salt || nonce || ciphertext)
/// 解密后为 JSON HashMap<String, String>

#[derive(Debug, Serialize, Deserialize, Default)]
struct CredentialMap {
    entries: HashMap<String, String>,
}

/// AES-256-GCM 凭据存储
pub struct AesStore {
    pub path: PathBuf,
    master_key: [u8; KEY_SIZE],
    salt: [u8; SALT_SIZE],
}

impl AesStore {
    /// 创建 AesStore，使用机器特征派生密钥自动解锁
    pub fn new() -> Self {
        let path = dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".rssh")
            .join("credentials.enc");

        // 从机器特征派生固定主密钥（用户无感知）
        let machine_id = Self::machine_id();
        let (key, salt) = Self::derive_machine_key(&machine_id);

        let mut store = AesStore {
            path,
            master_key: key,
            salt,
        };

        // 如果凭据文件已存在，用文件中的 salt 重新派生密钥
        if store.path.exists() {
            if let Ok(file_salt) = store.read_salt() {
                store.salt = file_salt;
                store.master_key = Self::derive_key_from_salt(&machine_id, &file_salt);
            }
        }

        store
    }

    /// 生成机器唯一标识（hostname + username）
    fn machine_id() -> String {
        let hostname = std::env::var("HOSTNAME")
            .or_else(|_| std::env::var("HOST"))
            .unwrap_or_else(|_| "unknown-host".to_string());
        let username = std::env::var("USER")
            .or_else(|_| std::env::var("USERNAME"))
            .unwrap_or_else(|_| "unknown-user".to_string());
        format!("rssh:{}:{}", hostname, username)
    }

    /// 从机器标识派生密钥和 salt
    fn derive_machine_key(machine_id: &str) -> ([u8; KEY_SIZE], [u8; SALT_SIZE]) {
        let mut salt = [0u8; SALT_SIZE];
        // 用 machine_id 的哈希生成固定 salt
        let hash = SimpleHash::hash(machine_id.as_bytes());
        salt.copy_from_slice(&hash[..SALT_SIZE]);

        let key = Self::derive_key_from_salt(machine_id, &salt);
        (key, salt)
    }

    /// 从 machine_id + salt 派生密钥
    fn derive_key_from_salt(machine_id: &str, salt: &[u8; SALT_SIZE]) -> [u8; KEY_SIZE] {
        // 使用多轮哈希派生密钥（替代 argon2 简化依赖）
        let mut material = Vec::new();
        material.extend_from_slice(b"rssh-credential-key-v1:");
        material.extend_from_slice(machine_id.as_bytes());
        material.extend_from_slice(salt);

        // 多轮 SHA-256 派生
        let mut hash = SimpleHash::hash(&material);
        for i in 0..1000u32 {
            let mut round = Vec::new();
            round.extend_from_slice(&hash);
            round.extend_from_slice(&i.to_le_bytes());
            hash = SimpleHash::hash(&round);
        }

        let mut key = [0u8; KEY_SIZE];
        key.copy_from_slice(&hash);
        key
    }

    /// 从凭据文件读取 salt
    fn read_salt(&self) -> Result<[u8; SALT_SIZE], AppError> {
        let content = fs::read_to_string(&self.path)?;
        let decoded = BASE64_STANDARD
            .decode(content.trim())
            .map_err(|e| AppError::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string())))?;

        if decoded.len() < SALT_SIZE {
            return Err(AppError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "凭据文件格式无效",
            )));
        }

        let mut salt = [0u8; SALT_SIZE];
        salt.copy_from_slice(&decoded[..SALT_SIZE]);
        Ok(salt)
    }

    /// 凭据文件是否存在
    pub fn exists(&self) -> bool {
        self.path.exists()
    }

    fn read_map(&self) -> Result<CredentialMap, AppError> {
        if !self.path.exists() {
            return Ok(CredentialMap::default());
        }

        let content = fs::read_to_string(&self.path)?;
        let decoded = BASE64_STANDARD
            .decode(content.trim())
            .map_err(|e| AppError::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string())))?;

        if decoded.len() < SALT_SIZE + NONCE_SIZE {
            return Ok(CredentialMap::default());
        }

        let nonce_bytes = &decoded[SALT_SIZE..SALT_SIZE + NONCE_SIZE];
        let ciphertext = &decoded[SALT_SIZE + NONCE_SIZE..];

        let nonce = Nonce::from_slice(nonce_bytes);
        let cipher = Aes256Gcm::new_from_slice(&self.master_key)
            .map_err(|e| AppError::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string())))?;

        let plaintext = cipher
            .decrypt(nonce, ciphertext)
            .map_err(|_| AppError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "解密失败",
            )))?;

        serde_json::from_slice(&plaintext)
            .map_err(|e| AppError::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string())))
    }

    fn write_map(&self, map: &CredentialMap) -> Result<(), AppError> {
        let json = serde_json::to_vec(map)
            .map_err(|e| AppError::Io(std::io::Error::other(e.to_string())))?;

        let cipher = Aes256Gcm::new_from_slice(&self.master_key)
            .map_err(|e| AppError::Io(std::io::Error::other(e.to_string())))?;

        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let ciphertext = cipher
            .encrypt(&nonce, json.as_ref())
            .map_err(|e| AppError::Io(std::io::Error::other(e.to_string())))?;

        let mut combined = Vec::with_capacity(SALT_SIZE + NONCE_SIZE + ciphertext.len());
        combined.extend_from_slice(&self.salt);
        combined.extend_from_slice(&nonce);
        combined.extend_from_slice(&ciphertext);

        let encoded = BASE64_STANDARD.encode(&combined);

        // 确保目录存在
        if let Some(parent) = self.path.parent() {
            if !parent.exists() {
                fs::create_dir_all(parent)?;
            }
        }

        atomic_write(&self.path, encoded.as_bytes())?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&self.path, fs::Permissions::from_mode(0o600))?;
        }

        Ok(())
    }
}

impl crate::cred::CredentialStore for AesStore {
    fn store(&self, name: &str, password: &str) -> Result<(), AppError> {
        let mut map = self.read_map().unwrap_or_default();
        map.entries.insert(name.to_string(), password.to_string());
        self.write_map(&map)
    }

    fn retrieve(&self, name: &str) -> Result<String, AppError> {
        let map = self.read_map()?;
        map.entries
            .get(name)
            .cloned()
            .ok_or_else(|| AppError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("凭据 '{name}' 不存在"),
            )))
    }

    fn delete(&self, name: &str) -> Result<(), AppError> {
        let mut map = self.read_map()?;
        map.entries
            .remove(name)
            .ok_or_else(|| AppError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("凭据 '{name}' 不存在"),
            )))?;
        self.write_map(&map)
    }

    fn rename(&self, old_name: &str, new_name: &str) -> Result<(), AppError> {
        let mut map = self.read_map()?;
        let password = map
            .entries
            .remove(old_name)
            .ok_or_else(|| AppError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("凭据 '{old_name}' 不存在"),
            )))?;
        map.entries.insert(new_name.to_string(), password);
        self.write_map(&map)
    }
}

impl Drop for AesStore {
    fn drop(&mut self) {
        self.master_key.fill(0);
        self.salt.fill(0);
    }
}

/// 简单的 SHA-256 哈希实现（避免引入额外依赖）
pub struct SimpleHash;

impl SimpleHash {
    pub fn hash(data: &[u8]) -> [u8; 32] {
        use std::num::Wrapping;
        // SHA-256 常量
        const K: [u32; 64] = [
            0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5,
            0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
            0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3,
            0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
            0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc,
            0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
            0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
            0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
            0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
            0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
            0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3,
            0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
            0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5,
            0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
            0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208,
            0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
        ];

        // 初始哈希值
        let mut h: [Wrapping<u32>; 8] = [
            Wrapping(0x6a09e667), Wrapping(0xbb67ae85),
            Wrapping(0x3c6ef372), Wrapping(0xa54ff53a),
            Wrapping(0x510e527f), Wrapping(0x9b05688c),
            Wrapping(0x1f83d9ab), Wrapping(0x5be0cd19),
        ];

        // 预处理：填充
        let bit_len = (data.len() as u64) * 8;
        let mut padded = data.to_vec();
        padded.push(0x80);
        while padded.len() % 64 != 56 {
            padded.push(0);
        }
        padded.extend_from_slice(&bit_len.to_be_bytes());

        // 处理每个 512-bit 块
        for chunk in padded.chunks(64) {
            let mut w = [Wrapping(0u32); 64];
            for i in 0..16 {
                w[i] = Wrapping(u32::from_be_bytes([
                    chunk[i * 4],
                    chunk[i * 4 + 1],
                    chunk[i * 4 + 2],
                    chunk[i * 4 + 3],
                ]));
            }
            for i in 16..64 {
                let s0 = w[i - 15].0.rotate_right(7) ^ w[i - 15].0.rotate_right(18) ^ (w[i - 15].0 >> 3);
                let s1 = w[i - 2].0.rotate_right(17) ^ w[i - 2].0.rotate_right(19) ^ (w[i - 2].0 >> 10);
                w[i] = Wrapping(s0.wrapping_add(w[i - 16].0).wrapping_add(s1).wrapping_add(w[i - 7].0));
            }

            let mut a = h[0]; let mut b = h[1]; let mut c = h[2]; let mut d = h[3];
            let mut e = h[4]; let mut f = h[5]; let mut g = h[6]; let mut hh = h[7];

            for i in 0..64 {
                let s1 = e.0.rotate_right(6) ^ e.0.rotate_right(11) ^ e.0.rotate_right(25);
                let ch = (e.0 & f.0) ^ ((!e.0) & g.0);
                let temp1 = Wrapping(hh.0.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i].0));
                let s0 = a.0.rotate_right(2) ^ a.0.rotate_right(13) ^ a.0.rotate_right(22);
                let maj = (a.0 & b.0) ^ (a.0 & c.0) ^ (b.0 & c.0);
                let temp2 = Wrapping(s0.wrapping_add(maj));

                hh = g; g = f; f = e; e = Wrapping(d.0.wrapping_add(temp1.0));
                d = c; c = b; b = a; a = Wrapping(temp1.0.wrapping_add(temp2.0));
            }

            h[0] = Wrapping(h[0].0.wrapping_add(a.0));
            h[1] = Wrapping(h[1].0.wrapping_add(b.0));
            h[2] = Wrapping(h[2].0.wrapping_add(c.0));
            h[3] = Wrapping(h[3].0.wrapping_add(d.0));
            h[4] = Wrapping(h[4].0.wrapping_add(e.0));
            h[5] = Wrapping(h[5].0.wrapping_add(f.0));
            h[6] = Wrapping(h[6].0.wrapping_add(g.0));
            h[7] = Wrapping(h[7].0.wrapping_add(hh.0));
        }

        let mut result = [0u8; 32];
        for i in 0..8 {
            result[i * 4..i * 4 + 4].copy_from_slice(&h[i].0.to_be_bytes());
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sha256_known_vector() {
        // SHA-256("") = e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855
        let hash = SimpleHash::hash(b"");
        assert_eq!(
            hex::encode(hash),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn test_sha256_abc() {
        // SHA-256("abc") = ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad
        let hash = SimpleHash::hash(b"abc");
        assert_eq!(
            hex::encode(hash),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}

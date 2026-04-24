use aes_gcm::{
    aead::{Aead, AeadCore, KeyInit, OsRng},
    Aes256Gcm, Nonce,
};
use argon2::Argon2;
use base64::{prelude::BASE64_STANDARD, Engine};
use rand_core::RngCore;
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
    master_key: Option<[u8; KEY_SIZE]>,
    salt: Option<[u8; SALT_SIZE]>,
}

impl AesStore {
    pub fn new() -> Self {
        let path = dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".rssh")
            .join("credentials.enc");
        AesStore {
            path,
            master_key: None,
            salt: None,
        }
    }

    /// 设置主密码（派生密钥）
    pub fn set_master_password(&mut self, password: &str) -> Result<(), AppError> {
        let mut salt = [0u8; SALT_SIZE];
        OsRng.fill_bytes(&mut salt);
        let key = derive_key(password.as_bytes(), &salt)?;
        self.master_key = Some(key);
        self.salt = Some(salt);
        Ok(())
    }

    /// 用已有主密码解锁（需要先加载凭据文件获取 salt）
    pub fn unlock(&mut self, password: &str) -> Result<(), AppError> {
        if !self.path.exists() {
            return Err(AppError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "凭据文件不存在",
            )));
        }

        let content = fs::read_to_string(&self.path)?;
        let decoded = BASE64_STANDARD
            .decode(content.trim())
            .map_err(|e| AppError::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string())))?;

        if decoded.len() < SALT_SIZE + NONCE_SIZE {
            return Err(AppError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "凭据文件格式无效",
            )));
        }

        let mut salt = [0u8; SALT_SIZE];
        salt.copy_from_slice(&decoded[..SALT_SIZE]);

        let key = derive_key(password.as_bytes(), &salt)?;
        self.master_key = Some(key);
        self.salt = Some(salt);

        // 验证密钥是否正确（尝试解密）
        if self.read_map().is_err() {
            self.master_key = None;
            self.salt = None;
            return Err(AppError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "主密码错误",
            )));
        }

        Ok(())
    }

    /// 是否已解锁
    pub fn is_unlocked(&self) -> bool {
        self.master_key.is_some()
    }

    /// 凭据文件是否存在
    pub fn exists(&self) -> bool {
        self.path.exists()
    }

    fn read_map(&self) -> Result<CredentialMap, AppError> {
        let key = self
            .master_key
            .ok_or_else(|| AppError::Io(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "未解锁",
            )))?;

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
        let cipher = Aes256Gcm::new_from_slice(&key)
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
        let key = self
            .master_key
            .ok_or_else(|| AppError::Io(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "未解锁",
            )))?;

        let salt = self
            .salt
            .ok_or_else(|| AppError::Io(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "未解锁",
            )))?;

        let json = serde_json::to_vec(map)
            .map_err(|e| AppError::Io(std::io::Error::new(std::io::ErrorKind::Other, e.to_string())))?;

        let cipher = Aes256Gcm::new_from_slice(&key)
            .map_err(|e| AppError::Io(std::io::Error::new(std::io::ErrorKind::Other, e.to_string())))?;

        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let ciphertext = cipher
            .encrypt(&nonce, json.as_ref())
            .map_err(|e| AppError::Io(std::io::Error::new(std::io::ErrorKind::Other, e.to_string())))?;

        let mut combined = Vec::with_capacity(SALT_SIZE + NONCE_SIZE + ciphertext.len());
        combined.extend_from_slice(&salt);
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
                format!("凭据 '{}' 不存在", name),
            )))
    }

    fn delete(&self, name: &str) -> Result<(), AppError> {
        let mut map = self.read_map()?;
        map.entries
            .remove(name)
            .ok_or_else(|| AppError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("凭据 '{}' 不存在", name),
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
                format!("凭据 '{}' 不存在", old_name),
            )))?;
        map.entries.insert(new_name.to_string(), password);
        self.write_map(&map)
    }
}

impl Drop for AesStore {
    fn drop(&mut self) {
        if let Some(ref mut key) = self.master_key {
            key.fill(0);
        }
        if let Some(ref mut salt) = self.salt {
            salt.fill(0);
        }
    }
}

/// 使用 Argon2 从密码派生密钥
pub fn derive_key(password: &[u8], salt: &[u8]) -> Result<[u8; KEY_SIZE], AppError> {
    let argon2 = Argon2::default();
    let mut key = [0u8; KEY_SIZE];
    argon2
        .hash_password_into(password, salt, &mut key)
        .map_err(|e| AppError::Io(std::io::Error::new(std::io::ErrorKind::Other, e.to_string())))?;
    Ok(key)
}

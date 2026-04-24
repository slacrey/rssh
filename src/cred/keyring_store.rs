use crate::config::loader::AppError;
use crate::cred::CredentialStore;

const SERVICE_NAME: &str = "rssh";

/// OS Keyring 凭据存储
pub struct KeyringStore;

impl KeyringStore {
    pub fn new() -> Self {
        KeyringStore
    }

    /// 检查 keyring 是否可用
    pub fn is_available(&self) -> bool {
        // 尝试创建一个测试条目来验证 keyring 可用
        match keyring::Entry::new(SERVICE_NAME, "__rssh_test__") {
            Ok(_) => true,
            Err(_) => false,
        }
    }
}

impl CredentialStore for KeyringStore {
    fn store(&self, name: &str, password: &str) -> Result<(), AppError> {
        let entry = keyring::Entry::new(SERVICE_NAME, name)
            .map_err(|e| AppError::Io(std::io::Error::new(std::io::ErrorKind::Other, e.to_string())))?;
        entry
            .set_password(password)
            .map_err(|e| AppError::Io(std::io::Error::new(std::io::ErrorKind::Other, e.to_string())))?;
        Ok(())
    }

    fn retrieve(&self, name: &str) -> Result<String, AppError> {
        let entry = keyring::Entry::new(SERVICE_NAME, name)
            .map_err(|e| AppError::Io(std::io::Error::new(std::io::ErrorKind::Other, e.to_string())))?;
        entry
            .get_password()
            .map_err(|e| AppError::Io(std::io::Error::new(std::io::ErrorKind::Other, e.to_string())))
    }

    fn delete(&self, name: &str) -> Result<(), AppError> {
        let entry = keyring::Entry::new(SERVICE_NAME, name)
            .map_err(|e| AppError::Io(std::io::Error::new(std::io::ErrorKind::Other, e.to_string())))?;
        entry
            .delete_credential()
            .map_err(|e| AppError::Io(std::io::Error::new(std::io::ErrorKind::Other, e.to_string())))
    }

    fn rename(&self, old_name: &str, new_name: &str) -> Result<(), AppError> {
        // 最佳努力：读取旧密码，存储到新名称，删除旧条目
        let password = self.retrieve(old_name)?;
        self.store(new_name, &password)?;
        // 忽略删除失败（旧条目可能已不存在）
        let _ = self.delete(old_name);
        Ok(())
    }
}

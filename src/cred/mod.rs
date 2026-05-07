pub mod aes_store;
pub mod keyring_store;

use crate::config::loader::AppError;

/// 凭据存储 trait
pub trait CredentialStore: Send + Sync {
    fn store(&self, name: &str, password: &str) -> Result<(), AppError>;
    fn retrieve(&self, name: &str) -> Result<String, AppError>;
    fn delete(&self, name: &str) -> Result<(), AppError>;
    fn rename(&self, old_name: &str, new_name: &str) -> Result<(), AppError>;
}

/// 获取凭据存储（优先 AesStore 文件加密存储）
pub fn get_credential_store() -> Box<dyn CredentialStore> {
    Box::new(aes_store::AesStore::new())
}

/// 存储密码到凭据存储
pub fn store_password(name: &str, password: &str) -> Result<(), AppError> {
    get_credential_store().store(name, password)
}

/// 从凭据存储获取密码
pub fn retrieve_password(name: &str) -> Result<String, AppError> {
    get_credential_store().retrieve(name)
}

/// 删除凭据存储中的密码
pub fn delete_password(name: &str) -> Result<(), AppError> {
    get_credential_store().delete(name)
}

/// 重命名凭据存储中的密码
pub fn rename_password(old_name: &str, new_name: &str) -> Result<(), AppError> {
    get_credential_store().rename(old_name, new_name)
}

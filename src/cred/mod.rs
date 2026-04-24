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

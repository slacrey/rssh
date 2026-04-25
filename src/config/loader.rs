#![allow(dead_code)]
use crate::config::model::AppConfig;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// 应用错误类型
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("IO 错误: {0}")]
    Io(#[from] std::io::Error),
    #[error("配置解析错误: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("配置序列化错误: {0}")]
    Serialize(#[from] toml::ser::Error),
    #[error("配置验证失败: {0}")]
    Validation(String),
    #[error("无 home 目录")]
    NoHomeDir,
}

/// 获取 rssh 配置目录
pub fn config_dir() -> Result<PathBuf, AppError> {
    dirs::home_dir()
        .map(|h| h.join(".rssh"))
        .ok_or(AppError::NoHomeDir)
}

/// 获取配置文件路径
pub fn config_path() -> Result<PathBuf, AppError> {
    Ok(config_dir()?.join("config.toml"))
}

/// 加载配置文件
pub fn load_config() -> Result<AppConfig, AppError> {
    let path = config_path()?;

    if !path.exists() {
        let config = AppConfig::default();
        save_config(&config)?;
        return Ok(config);
    }

    let content = fs::read_to_string(&path)?;
    let config: AppConfig = toml::from_str(&content)?;
    Ok(config)
}

/// 保存配置文件（原子写入）
pub fn save_config(config: &AppConfig) -> Result<(), AppError> {
    let dir = config_dir()?;
    ensure_dir(&dir)?;

    let content = toml::to_string_pretty(config)?;
    atomic_write(config_path()?.as_path(), content.as_bytes())?;

    // 设置文件权限 0600（仅 Unix）
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let path = config_path()?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    }

    Ok(())
}

/// 确保目录存在且权限正确
fn ensure_dir(dir: &Path) -> Result<(), AppError> {
    if !dir.exists() {
        fs::create_dir_all(dir)?;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }

    Ok(())
}

/// 原子写入：先写临时文件，再 rename
/// Unix: fs::rename 自动覆盖目标
/// Windows: 先删除目标文件再 rename
pub fn atomic_write(path: &Path, content: &[u8]) -> Result<(), AppError> {
    let _parent = path.parent().ok_or_else(|| {
        AppError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "path has no parent directory",
        ))
    })?;

    let temp_path = path.with_extension("toml.tmp");

    {
        let mut file = fs::File::create(&temp_path)?;
        file.write_all(content)?;
        file.flush()?;
    }

    #[cfg(unix)]
    {
        fs::rename(&temp_path, path)?;
    }

    #[cfg(not(unix))]
    {
        if path.exists() {
            fs::remove_file(path)?;
        }
        fs::rename(&temp_path, path)?;
    }

    Ok(())
}

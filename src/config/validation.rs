use crate::config::model::{AppConfig, AuthType, Connection};

/// 验证错误
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidationError {
    HostRequired,
    UserRequired,
    NameRequired,
    PortOutOfRange(u16),
    DuplicateName(String),
    KeyPathNotFound(String),
    KeyPathWorldReadable(String),
    ProxyJumpCycle(String),
    ProxyJumpNotFound(String, String),
    ProxyJumpPasswordAuth(String),
}

impl std::fmt::Display for ValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ValidationError::HostRequired => write!(f, "主机名不能为空"),
            ValidationError::UserRequired => write!(f, "用户名不能为空"),
            ValidationError::NameRequired => write!(f, "连接名称不能为空"),
            ValidationError::PortOutOfRange(p) => write!(f, "端口号 {} 超出范围（1-65535）", p),
            ValidationError::DuplicateName(n) => write!(f, "连接名称 '{}' 已存在", n),
            ValidationError::KeyPathNotFound(p) => write!(f, "密钥文件不存在: {}", p),
            ValidationError::KeyPathWorldReadable(p) => {
                write!(f, "密钥文件权限过于开放（不能为 world-readable）: {}", p)
            }
            ValidationError::ProxyJumpCycle(name) => {
                write!(f, "跳板链存在循环引用，涉及: {}", name)
            }
            ValidationError::ProxyJumpNotFound(conn, jump) => {
                write!(f, "连接 '{}' 的跳板机 '{}' 不存在", conn, jump)
            }
            ValidationError::ProxyJumpPasswordAuth(conn) => {
                write!(
                    f,
                    "连接 '{}' 被其他连接引用为跳板机，但使用密码认证。跳板机仅支持密钥/ssh-agent 认证",
                    conn
                )
            }
        }
    }
}

impl std::error::Error for ValidationError {}

/// 验证单个连接的字段
pub fn validate_connection(conn: &Connection, existing_names: &[&str]) -> Vec<ValidationError> {
    let mut errors = Vec::new();

    if conn.name.trim().is_empty() {
        errors.push(ValidationError::NameRequired);
    }
    if conn.host.trim().is_empty() {
        errors.push(ValidationError::HostRequired);
    }
    if conn.user.trim().is_empty() {
        errors.push(ValidationError::UserRequired);
    }
    if conn.port == 0 {
        errors.push(ValidationError::PortOutOfRange(0));
    }

    // 名称唯一性（排除自身）
    for &name in existing_names {
        if name == conn.name {
            errors.push(ValidationError::DuplicateName(conn.name.clone()));
            break;
        }
    }

    // 密钥文件验证
    if matches!(conn.auth_type, AuthType::Key | AuthType::EncryptedKey) {
        if let Some(key_path) = &conn.key_path {
            let expanded = expand_tilde(key_path);
            let path = std::path::Path::new(&expanded);
            if !path.exists() {
                errors.push(ValidationError::KeyPathNotFound(key_path.clone()));
            } else {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    if let Ok(metadata) = path.metadata() {
                        let mode = metadata.permissions().mode();
                        if mode & 0o004 != 0 {
                            errors.push(ValidationError::KeyPathWorldReadable(
                                key_path.clone(),
                            ));
                        }
                    }
                }
            }
        }
    }

    errors
}

/// 检测 ProxyJump 循环引用
pub fn detect_proxy_jump_cycle(config: &AppConfig) -> Vec<ValidationError> {
    let mut errors = Vec::new();
    let mut visited = std::collections::HashSet::new();

    for conn in &config.connections {
        visited.clear();
        if has_cycle(config, &conn.name, &mut visited) {
            errors.push(ValidationError::ProxyJumpCycle(conn.name.clone()));
        }
    }

    errors.dedup();
    errors
}

fn has_cycle(config: &AppConfig, start: &str, visited: &mut std::collections::HashSet<String>) -> bool {
    if !visited.insert(start.to_string()) {
        return true;
    }
    if let Some(conn) = config.find_connection(start) {
        if let Some(ref jump) = conn.proxy_jump {
            return has_cycle(config, jump, visited);
        }
    }
    false
}

/// 验证 ProxyJump 引用是否存在
pub fn validate_proxy_jump_refs(config: &AppConfig) -> Vec<ValidationError> {
    let mut errors = Vec::new();
    let names: std::collections::HashSet<&str> =
        config.connections.iter().map(|c| c.name.as_str()).collect();

    for conn in &config.connections {
        if let Some(ref jump) = conn.proxy_jump {
            if !names.contains(jump.as_str()) {
                errors.push(ValidationError::ProxyJumpNotFound(
                    conn.name.clone(),
                    jump.clone(),
                ));
            }
        }
    }

    errors
}

/// 验证跳板机不使用密码认证（决策 #13）
pub fn validate_jump_host_auth(config: &AppConfig) -> Vec<ValidationError> {
    let mut errors = Vec::new();

    // 收集所有被引用为跳板机的连接名称
    let jump_names: std::collections::HashSet<&str> = config
        .connections
        .iter()
        .filter_map(|c| c.proxy_jump.as_deref())
        .collect();

    for conn in &config.connections {
        if jump_names.contains(conn.name.as_str())
            && matches!(conn.auth_type, AuthType::Password)
        {
            errors.push(ValidationError::ProxyJumpPasswordAuth(conn.name.clone()));
        }
    }

    errors
}

/// 完整配置验证
pub fn validate_config(config: &AppConfig) -> Vec<ValidationError> {
    let mut errors = Vec::new();

    // 重复名称检测
    let dupes = config.duplicate_names();
    for name in dupes {
        errors.push(ValidationError::DuplicateName(name));
    }

    // 单个连接字段验证
    for conn in &config.connections {
        let existing: Vec<&str> = config
            .connections
            .iter()
            .filter(|c| c.name != conn.name)
            .map(|c| c.name.as_str())
            .collect();
        errors.extend(validate_connection(conn, &existing));
    }

    // ProxyJump 验证
    errors.extend(detect_proxy_jump_cycle(config));
    errors.extend(validate_proxy_jump_refs(config));
    errors.extend(validate_jump_host_auth(config));

    errors
}

/// 路径中 ~ 展开为 home 目录
pub fn expand_tilde(path: &str) -> String {
    if let Some(stripped) = path.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return format!("{}/{}", home.display(), stripped);
        }
    }
    if path == "~" {
        if let Some(home) = dirs::home_dir() {
            return home.display().to_string();
        }
    }
    path.to_string()
}
